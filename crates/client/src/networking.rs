use env_file;
rustuse russh::client;
use russh::client::AuthResult;
use russh::keys::PublicKeyOrCertificate;
use russh_sftp::client::SftpSession;
use std::io::{Read, Write};
use std::process::{Command, Output};
use std::sync::Arc;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Connection {
    addr: String,
    tcp_port: String,
    password: String,
    user: String,
    path: String,
    target: String,
}

impl Connection {
    fn new() -> Connection {
        Connection {
            addr: env_file::read("ADRESS").unwrap_or("default_key".to_string()),
            tcp_port: env_file::read("TCP_PORT").unwrap_or("default_key".to_string()),
            password: env_file::read("PASSWORD").unwrap_or("default_key".to_string()),
            path: "".to_string(),
            target: "".to_string(),
            user: "".to_string(),
        }
    }
    fn set_user(&mut self, user: String) {
        self.user = user;
    }
    fn set_path(&mut self, path: String) {
        self.path = path;
    }
    fn set_target(&mut self, target: String) {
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

fn start_connection_tailscale() -> Output {
    Command::new("tailscale")
        .arg("up")
        .output()
        .expect("failed to execute process")
}

fn auth_connection_tailscale() -> Output {
    let auth_key = env_file::read("TS_AUTH_KEY").unwrap_or("default_key".to_string());
    Command::new("tailscale")
        .arg("login")
        .arg(format!("--auth-key={}", auth_key))
        .output()
        .expect("failed to execute process")
}

fn ping_connection_tailscale(conn: Connection) -> Output {
    Command::new("tailscale")
        .arg(format!("ping {}", conn.addr))
        .output()
        .expect("failed to execute process")
}

fn stop_connection_tailscale() -> Output {
    Command::new("tailscale")
        .arg("down")
        .output()
        .expect("failed to execute process")
}

async fn send_data(conn: Connection) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let config = Arc::new(client::Config::default());
    let addr = format!("{}:{}", conn.addr, conn.tcp_port);

    let mut session = client::connect(config, addr, ClientHandler).await?;

    match session
        .authenticate_password(&conn.user, &conn.password)
        .await?
    {
        AuthResult::Success => {}
        AuthResult::Failure {
            remaining_methods,
            partial_success,
        } => {
            return Err(Box::from(format!(
                "authentication failed (remaining methods: {:?}, partial: {})",
                remaining_methods, partial_success
            )));
        }
    }

    let channel = session.channel_open_session().await?;
    channel.request_subsystem(true, "sftp").await?;
    let sftp = SftpSession::new(channel.into_stream()).await?;

    let mut local_file = File::open(&conn.path).await?;
    let mut remote_file = sftp.create(&conn.target).await?;

    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let bits = local_file.read(&mut buffer).await?;
        if bits == 0 {
            break;
        }
        remote_file.write_all(&buffer[..bits]).await?;
    }
    remote_file.shutdown().await?;
    sftp.close().await?;
    session
        .disconnect(russh::Disconnect::ByApplication, "done", "en")
        .await?;

    Ok(())
}
