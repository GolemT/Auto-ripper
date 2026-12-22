use anyhow::{Context, anyhow};
use directories::ProjectDirs;
use ripper_core::networking::Server;
use serde::{Deserialize, Serialize};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub server_address: String,
    #[serde(default = "default_port")]
    pub server_port: u16,
    pub server_user: String,
    pub server_password: String,
    pub remote_dir: String,
    pub tailscale_auth_key: String,
}

impl Config {
    pub fn server(&self) -> Server {
        Server::new(
            &self.server_address,
            &self.server_user,
            &self.server_password,
            self.server_port,
        )
    }

    fn write_config_file(content: String) -> anyhow::Result<()> {
        let path = path()?;
        if !path.exists() {
            let Some(parent_dir) = path.parent() else {
                return Err(anyhow!("Path did not return a valid parent directory"));
            };
            std::fs::create_dir_all(parent_dir)?;
            std::fs::write(&path, content)?;
            #[cfg(unix)] // On linux, make the file readable only by user
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        }
        Ok(())
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let toml_string = toml::to_string_pretty(self)?;
        Config::write_config_file(toml_string)?;
        Ok(())
    }

    pub fn load() -> anyhow::Result<Option<Config>> {
        let path = path()?;
        if !path.exists() {
            return Ok(None);
        }
        let file = std::fs::read_to_string(path)?;
        let config = parse(file.as_str())?;
        Ok(Some(config))
    }
}

pub fn path() -> anyhow::Result<PathBuf> {
    let path = ProjectDirs::from("", "", "auto-ripper")
        .context("No home directory found")?
        .config_dir()
        .join("config.toml");
    Ok(path)
}
fn parse(text: &str) -> anyhow::Result<Config> {
    let config: Config = toml::from_str(text)?;
    Ok(config)
}

fn default_port() -> u16 {
    22
}
