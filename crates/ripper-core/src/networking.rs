use crate::RipperError;
use crate::error;
use log::{debug, error, info, warn};
use russh::client;
use russh::client::AuthResult;
use russh::keys::PublicKeyOrCertificate;
use russh::keys::ssh_key::Fingerprint;
use russh_sftp::client::SftpSession;
use std::fmt;
use std::path::Path;
use std::process::{Command, Output};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::progress::{ProgressHandle, Unit};

pub struct Server {
    addr: String,
    tcp_port: u16,
    password: String,
    user: String,
    host_key: HostKey,
}

impl Server {
    /// `host_key` is the server's expected SSH host key fingerprint. Connections
    /// to a server presenting any other key are refused before authenticating,
    /// so the password never reaches an impostor.
    pub fn new(address: &str, user: &str, password: &str, port: u16, host_key: HostKey) -> Self {
        Self {
            addr: address.to_string(),
            password: password.to_string(),
            user: user.to_string(),
            tcp_port: port,
            host_key,
        }
    }
}

/// An SSH host key fingerprint in OpenSSH format, e.g. `SHA256:AbC123…`, as
/// printed by `ssh-keygen -lF <host>` or `ssh-keygen -lf <key>.pub`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostKey(Fingerprint);

impl FromStr for HostKey {
    type Err = RipperError;

    fn from_str(s: &str) -> error::Result<Self> {
        Fingerprint::from_str(s.trim())
            .map(HostKey)
            .map_err(|_| RipperError::InvalidHostKey {
                value: s.to_string(),
            })
    }
}

impl fmt::Display for HostKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// The key the server actually presented: its type (e.g. `ssh-ed25519`) and
/// fingerprint, hashed the same way as the expected one.
type SeenKey = Arc<Mutex<Option<(String, Fingerprint)>>>;

struct ClientHandler {
    expected: HostKey,
    seen: SeenKey,
}

impl client::Handler for ClientHandler {
    type Error = russh::Error;
    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = server_public_key else {
            warn!("Server presented an SSH certificate; only plain host keys are supported");
            return Ok(false);
        };
        let actual = key.fingerprint(self.expected.0.algorithm());
        let key_type = key.algorithm().to_string();
        *self.seen.lock().unwrap() = Some((key_type.clone(), actual));

        if actual == self.expected.0 {
            debug!("Server host key verified ({key_type} {actual})");
            Ok(true)
        } else {
            error!(
                "Server host key mismatch: expected {}, got {key_type} {actual}",
                self.expected
            );
            Ok(false)
        }
    }
}

// `tailscale up` alone triggers an interactive browser-auth flow and blocks
// until it completes if the device isn't already authenticated — on a fresh
// device that hangs forever with no way for the user to see the prompt.
// Passing --auth-key makes it non-interactive, so up and auth must happen in
// one call rather than a separate `up` followed by `login --auth-key=...`.
#[cfg(target_os = "linux")]
pub fn start_connection_tailscale(key: &str) -> error::Result<()> {
    info!("Starting connection to tailscale");
    // `up` errors out instead of silently resetting prefs unless every
    // non-default one — including the operator grant from setup — is
    // restated on the command line, so --operator has to go here too.
    let user = current_user()?;
    run_tailscale(&[
        "up",
        &format!("--auth-key={}", key),
        &format!("--operator={user}"),
    ])
}

#[cfg(target_os = "windows")]
pub fn start_connection_tailscale(key: &str) -> error::Result<()> {
    info!("Starting connection to tailscale");
    run_tailscale(&["up", &format!("--auth-key={}", key)])
}

// Ask the OS, not `$USER` — that env var can be stale or overridden by shell
// config and doesn't necessarily match who's actually running this.
#[cfg(target_os = "linux")]
fn current_user() -> error::Result<String> {
    let whoami = Command::new("whoami").output()?;
    if !whoami.status.success() {
        return Err(RipperError::UnknownUser);
    }
    Ok(String::from_utf8_lossy(&whoami.stdout).trim().to_string())
}

pub fn ping_server_tailscale(server: Server) -> Output {
    Command::new("tailscale")
        .arg(format!("ping {}", server.addr))
        .output()
        .expect("failed to execute process")
}

pub fn stop_tailscale_connection() -> error::Result<()> {
    info!("Disconnecting from tailscale");
    run_tailscale(&["down"])
}

// On Linux, `installer::grant_tailscale_operator` grants this user permanent
// control of the daemon at setup time, so plain `tailscale` calls work here
// with no elevation.
#[cfg(target_os = "linux")]
fn run_tailscale(args: &[&str]) -> error::Result<()> {
    let output = Command::new("tailscale").args(args).output()?;
    if !output.status.success() {
        use crate::RipperError;

        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(RipperError::Tailscale {
            args: args.join(" "),
            detail: stderr.into(),
        });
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
fn run_tailscale(args: &[&str]) -> error::Result<()> {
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
        return Err(RipperError::Tailscale {
            args: args.join(" "),
            detail: format!("tailscale failed: {}", status),
        });
    }
    Ok(())
}

pub async fn send_data(
    server: &Server,
    local: &Path,
    remote: &str,
    progress: &ProgressHandle,
) -> error::Result<()> {
    let config = Arc::new(client::Config::default());
    let addr = format!("{}:{}", server.addr, server.tcp_port);

    info!("Connecting to {addr}");
    let seen: SeenKey = Arc::default();
    let handler = ClientHandler {
        expected: server.host_key,
        seen: seen.clone(),
    };
    let connected = client::connect(config, addr, handler).await;
    let mut session = match connected {
        Ok(session) => session,
        Err(e) => {
            // russh reports a rejected key only as a generic error; turn it
            // into one that says what was expected and what the server sent.
            let seen = seen.lock().unwrap().take();
            if let Some((key_type, actual)) = seen
                && actual != server.host_key.0
            {
                return Err(RipperError::HostKeyMismatch {
                    expected: server.host_key.to_string(),
                    actual: actual.to_string(),
                    key_type,
                });
            }
            return Err(e.into());
        }
    };

    debug!("Authenticating as {}", server.user);
    match session
        .authenticate_password(&server.user, &server.password)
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
            return Err(RipperError::AuthFailed {
                user: server.user.clone(),
            });
        }
    }

    let channel = session.channel_open_session().await?;
    channel.request_subsystem(true, "sftp").await?;
    let sftp = SftpSession::new(channel.into_stream()).await?;
    debug!("SFTP session established");

    let mut local_file = File::open(&local).await?;
    let size = local_file.metadata().await?.len();
    let mut remote_file = sftp.create(remote).await?;
    info!("Uploading {} to {remote}", local.display());
    let file_name = local
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    progress.start(format!("Uploading {file_name}"), Unit::Bytes);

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
        progress.set(total, size);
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

#[cfg(test)]
mod tests {
    use super::*;

    // SHA-256 of the empty string, a well-formed fingerprint for parsing tests.
    const VALID: &str = "SHA256:47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU";

    #[test]
    fn host_key_round_trips_through_display() {
        let key: HostKey = VALID.parse().unwrap();
        assert_eq!(key.to_string(), VALID);
    }

    #[test]
    fn host_key_ignores_surrounding_whitespace() {
        let key: HostKey = format!("  {VALID}\n").parse().unwrap();
        assert_eq!(key.to_string(), VALID);
    }

    #[test]
    fn host_key_rejects_malformed_input() {
        for bad in [
            "",
            "SHA256:",
            "MD5:abc",
            "47DEQpj8HBSa",
            "SHA256:not base64!",
        ] {
            assert!(
                matches!(
                    bad.parse::<HostKey>(),
                    Err(RipperError::InvalidHostKey { .. })
                ),
                "{bad:?} should be rejected"
            );
        }
    }
}
