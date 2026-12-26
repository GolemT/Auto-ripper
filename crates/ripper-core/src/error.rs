use crate::Stage;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RipperError {
    #[error("I/O error")]
    Io(#[from] std::io::Error),

    #[error("SSH error")]
    Ssh(#[from] russh::Error),

    #[error("SFTP error")]
    Sftp(#[from] russh_sftp::client::error::Error),

    #[error("Zip error")]
    Zip(#[from] zip::result::ZipError),

    #[error("makemkvcon failed: {messages}")]
    MakeMkvFailed { messages: String },

    #[error("makeMKV exited successfully but produced no files in {}", path.display())]
    NoOutput { path: PathBuf },

    #[error("makemkv stdout was not piped")]
    StdoutNotPiped,

    // --- networking.rs / installer.rs
    #[error("authentication failed for user {user}")]
    AuthFailed { user: String },

    #[error(
        "server host key mismatch: expected {expected}, but the server sent {key_type} {actual}. \
         If the server's key changed on purpose, update the fingerprint in the settings; \
         otherwise someone may be intercepting the connection"
    )]
    HostKeyMismatch {
        expected: String,
        actual: String,
        key_type: String,
    },

    #[error("invalid host key fingerprint {value:?}: expected the form SHA256:...")]
    InvalidHostKey { value: String },

    #[error("tailscale {args} failed: {detail}")]
    Tailscale { args: String, detail: String },

    #[error("failed to determine current user")]
    UnknownUser,

    #[error("failed to install {package}: {detail}")]
    Install {
        package: &'static str,
        detail: String,
    },

    #[error(
        "invalid job name {name:?}: must be a single folder name, without path separators or `..`"
    )]
    InvalidJobName { name: String },

    #[error("{stage:?} stage failed")]
    Stage {
        stage: Stage,
        #[source]
        source: Box<RipperError>,
    },
}

pub type Result<T> = std::result::Result<T, RipperError>;
