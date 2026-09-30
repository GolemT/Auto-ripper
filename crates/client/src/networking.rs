use log::{debug, error, info};
use russh::client;
use russh::client::AuthResult;
use russh::keys::PublicKeyOrCertificate;
use russh_sftp::client::SftpSession;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::Arc;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::progress::{ProgressHandle, Unit};

// Baked into the binary at compile time from the build environment — never read
// from a file or looked up at runtime. Set ADDRESS/PASSWORD/TS_KEY before `cargo build`.
const ADDRESS: &str = env!("ADDRESS");
const PASSWORD: &str = env!("PASSWORD");
const TS_KEY: &str = env!("TS_KEY");

pub struct Connection {
    addr: String,
    tcp_port: String,
    password: String,
    user: String,
    path: PathBuf,
    target: String,
}

impl Connection {
    pub fn new() -> Connection {
        Connection {
            addr: ADDRESS.to_string(),
            password: PASSWORD.to_string(),
            user: "tech".to_string(),
            tcp_port: "22".to_string(),
            target: "".to_string(),
            path: PathBuf::new(),
        }
    }
    pub fn set_path(&mut self, path: PathBuf) {
        self.path = path;
    }
    pub fn set_target(&mut self, target: String) {
        self.target = target;
    }
}

struct ClientHandler;

impl client::Handler for ClientHandler {
    type Error = russh::Error;
    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        // TODO: actually verify the host key
        Ok(true)
    }
}

// `tailscale up` alone triggers an interactive browser-auth flow and blocks
// until it completes if the device isn't already authenticated — on a fresh
// device that hangs forever with no way for the user to see the prompt.
// Passing --auth-key makes it non-interactive, so up and auth must happen in
// one call rather than a separate `up` followed by `login --auth-key=...`.
#[cfg(target_os = "linux")]
pub fn start_connection_tailscale() -> Result<(), anyhow::Error> {
    info!("Starting connection to tailscale");
    // `up` errors out instead of silently resetting prefs unless every
    // non-default one — including the operator grant from setup — is
    // restated on the command line, so --operator has to go here too.
    let user = current_user()?;
    run_tailscale(&[
        "up",
        &format!("--auth-key={}", TS_KEY),
        &format!("--operator={user}"),
    ])
}

#[cfg(target_os = "windows")]
pub fn start_connection_tailscale() -> Result<(), anyhow::Error> {
    info!("Starting connection to tailscale");
    run_tailscale(&["up", &format!("--auth-key={}", TS_KEY)])
}

// Ask the OS, not `$USER` — that env var can be stale or overridden by shell
// config and doesn't necessarily match who's actually running this.
#[cfg(target_os = "linux")]
fn current_user() -> Result<String, anyhow::Error> {
    let whoami = Command::new("whoami").output()?;
    if !whoami.status.success() {
        anyhow::bail!("failed to determine current user");
    }
    Ok(String::from_utf8_lossy(&whoami.stdout).trim().to_string())
}

pub fn ping_connection_tailscale(conn: Connection) -> Output {
    Command::new("tailscale")
        .arg(format!("ping {}", conn.addr))
        .output()
        .expect("failed to execute process")
}

pub fn stop_connection_tailscale() -> Result<(), anyhow::Error> {
    info!("Disconnecting from tailscale");
    run_tailscale(&["down"])
}

// On Linux, `installer::grant_tailscale_operator` grants this user permanent
// control of the daemon at setup time, so plain `tailscale` calls work here
// with no elevation.
#[cfg(target_os = "linux")]
fn run_tailscale(args: &[&str]) -> Result<(), anyhow::Error> {
    let output = Command::new("tailscale").args(args).output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("tailscale {} failed: {stderr}", args.join(" "));
    }
    Ok(())
}

// Windows has no equivalent to Linux's operator grant — there's no way to
// give a non-admin user permanent control of the service (open feature
// request since 2021: github.com/tailscale/tailscale/issues/2791), so every
// `tailscale up`/`down` call needs to run elevated. We elevate only this one
// subprocess, not the whole app, via `Start-Process -Verb RunAs`, which
// raises a UAC prompt each call. `-PassThru` + `exit $p.ExitCode` makes
// powershell's own exit code mirror tailscale.exe's — `-Wait` alone only
// confirms Start-Process launched it, not whether it succeeded.
#[cfg(target_os = "windows")]
fn run_tailscale(args: &[&str]) -> Result<(), anyhow::Error> {
    let arg_list = args
        .iter()
        .map(|a| format!("'{a}'"))
        .collect::<Vec<_>>()
        .join(",");
    let status = Command::new("powershell")
        .args([
            "-Command",
            &format!(
                "$p = Start-Process tailscale.exe -ArgumentList {arg_list} -Verb RunAs -Wait -PassThru; exit $p.ExitCode"
            ),
        ])
        .status()?;

    if !status.success() {
        anyhow::bail!("tailscale {} failed: {status}", args.join(" "));
    }
    Ok(())
}

pub async fn send_data(
    conn: Connection,
    progress: Option<&ProgressHandle>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let config = Arc::new(client::Config::default());
    let addr = format!("{}:{}", conn.addr, conn.tcp_port);

    info!("Connecting to {addr}");
    let mut session = client::connect(config, addr, ClientHandler).await?;

    debug!("Authenticating as {}", conn.user);
    match session
        .authenticate_password(&conn.user, &conn.password)
        .await?
    {
        AuthResult::Success => {
            debug!("Authentication succeeded");
        }
        AuthResult::Failure {
            remaining_methods,
            partial_success,
        } => {
            error!(
                "authentication failed (remaining methods: {:?}, partial: {})",
                remaining_methods, partial_success
            );
            return Err(Box::from(format!(
                "authentication failed (remaining methods: {:?}, partial: {})",
                remaining_methods, partial_success
            )));
        }
    }

    let channel = session.channel_open_session().await?;
    channel.request_subsystem(true, "sftp").await?;
    let sftp = SftpSession::new(channel.into_stream()).await?;
    debug!("SFTP session established");

    let mut local_file = File::open(&conn.path).await?;
    let size = local_file.metadata().await?.len();
    let mut remote_file = sftp.create(&conn.target).await?;
    info!("Uploading {} to {}", conn.path.display(), conn.target);
    let file_name = conn
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if let Some(progress) = progress {
        progress.start(format!("Uploading {file_name}"), Unit::Bytes);
    }

    let mut buffer = vec![0u8; 256 * 1024];
    let mut total: u64 = 0;
    loop {
        let bits = local_file.read(&mut buffer).await?;
        if bits == 0 {
            break;
        }
        // Returns once the chunk is queued, russh-sftp keeps up to 8 writes
        // in flight, so this runs ahead of the server by at most a few MiB.
        remote_file.write_all(&buffer[..bits]).await?;
        total += bits as u64;
        if let Some(progress) = progress {
            progress.set(total, size);
        }
    }
    remote_file.shutdown().await?;
    sftp.close().await?;
    info!("Upload complete ({total} bytes)");
    session
        .disconnect(russh::Disconnect::ByApplication, "done", "en")
        .await?;
    debug!("Disconnected from remote");

    Ok(())
}
