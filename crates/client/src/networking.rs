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
pub fn start_connection_tailscale() -> Result<(), anyhow::Error> {
    info!("Starting connection to tailscale");
    let output = Command::new("tailscale")
        .arg("up")
        .arg(format!("--auth-key={}", TS_KEY))
        .output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("tailscale up failed: {stderr}");
    }
    Ok(())
}

pub fn ping_connection_tailscale(conn: Connection) -> Output {
    Command::new("tailscale")
        .arg(format!("ping {}", conn.addr))
        .output()
        .expect("failed to execute process")
}

pub fn stop_connection_tailscale() -> Result<(), anyhow::Error> {
    info!("Disconnecting from tailscale");
    let output = Command::new("tailscale").arg("down").output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("tailscale down failed: {stderr}");
    }
    Ok(())
}

pub async fn send_data(conn: Connection) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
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
    let mut remote_file = sftp.create(&conn.target).await?;
    info!("Uploading {} to {}", conn.path.display(), conn.target);

    let mut buffer = vec![0u8; 256 * 1024];
    let mut total: u64 = 0;
    loop {
        let bits = local_file.read(&mut buffer).await?;
        if bits == 0 {
            break;
        }
        remote_file.write_all(&buffer[..bits]).await?;
        total += bits as u64;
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
