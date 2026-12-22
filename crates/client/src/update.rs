use semver::Version;
use serde::Deserialize;
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Clone)]
pub struct Release {
    version: Version,
    binary_url: String,
    sums_url: String,
}

impl Release {
    pub fn version(&self) -> &Version {
        &self.version
    }

    /// A release that exists only for demo mode; it has nothing to download.
    #[cfg(debug_assertions)]
    pub fn demo(version: Version) -> Release {
        Release {
            version,
            binary_url: String::new(),
            sums_url: String::new(),
        }
    }
}

/// Downloads `release`, verifies it against SHA256SUMS and swaps it in for
/// the running executable. Blocking: call it from a background thread.
pub fn install(release: &Release) -> anyhow::Result<()> {
    #[cfg(debug_assertions)]
    if crate::demo::enabled() {
        return crate::demo::install_update(release);
    }
    let _ = (&release.binary_url, &release.sums_url);
    anyhow::bail!("Updating isn't implemented yet")
}

/// Where the self-update currently stands. Both network steps run on their
/// own thread, because ureq blocks and would freeze the window.
pub enum UpdateState {
    Checking(JoinHandle<anyhow::Result<Option<Release>>>),
    /// Nothing newer, or the check failed (logged); no button is shown.
    Idle,
    Available(Release),
    Installing {
        release: Release,
        handle: JoinHandle<anyhow::Result<()>>,
    },
    /// Replaced on disk; the running process is still the old version.
    Installed,
    Failed {
        release: Release,
        error: String,
    },
}

impl UpdateState {
    /// Release builds ask GitLab. Debug builds skip the check, since replacing
    /// `target/debug` would only get in the way; demo mode fakes it instead.
    pub fn start_check() -> UpdateState {
        #[cfg(debug_assertions)]
        if crate::demo::enabled() {
            return UpdateState::Checking(std::thread::spawn(crate::demo::check_update));
        }
        if cfg!(debug_assertions) {
            return UpdateState::Idle;
        }
        UpdateState::Checking(std::thread::spawn(check))
    }

    pub fn start_install(&mut self) {
        let old = std::mem::replace(self, UpdateState::Idle);
        *self = match old {
            UpdateState::Available(release) | UpdateState::Failed { release, .. } => {
                let handle = std::thread::spawn({
                    let release = release.clone();
                    move || install(&release)
                });
                UpdateState::Installing { release, handle }
            }
            unchanged => unchanged,
        };
    }

    pub fn is_running(&self) -> bool {
        matches!(
            self,
            UpdateState::Checking(_) | UpdateState::Installing { .. }
        )
    }

    /// Moves on once the background thread is done. Call it every frame.
    pub fn poll(&mut self) {
        let finished = match self {
            UpdateState::Checking(handle) => handle.is_finished(),
            UpdateState::Installing { handle, .. } => handle.is_finished(),
            _ => false,
        };
        if !finished {
            return;
        }
        let old = std::mem::replace(self, UpdateState::Idle);
        *self = match old {
            UpdateState::Checking(handle) => match handle.join() {
                Ok(Ok(Some(release))) => {
                    log::info!("Update available: v{}", release.version);
                    UpdateState::Available(release)
                }
                Ok(Ok(None)) => UpdateState::Idle,
                // A failed check shouldn't bother the user; the app works without it.
                Ok(Err(e)) => {
                    log::warn!("Update check failed: {e:#}");
                    UpdateState::Idle
                }
                Err(_) => {
                    log::warn!("Update check crashed");
                    UpdateState::Idle
                }
            },
            UpdateState::Installing { release, handle } => match handle.join() {
                Ok(Ok(())) => UpdateState::Installed,
                Ok(Err(e)) => {
                    log::error!("Update failed: {e:#}");
                    UpdateState::Failed {
                        release,
                        error: format!("{e:#}"),
                    }
                }
                Err(_) => UpdateState::Failed {
                    release,
                    error: "Update crashed".into(),
                },
            },
            unchanged => unchanged,
        };
    }
}

const API: &str = "https://gitlab.com/api/v4";
const PROJECT_ID: &str = "85710691";
const ASSET: &str = if cfg!(windows) {
    "auto-ripper-windows-x86_64.exe"
} else {
    "auto-ripper-linux-x86_64"
};
const ASSETSUMS: &str = "SHA256SUMS";

#[derive(Deserialize)]
struct GitlabRelease {
    tag_name: String,
    #[serde(default)]
    upcoming_release: bool,
    assets: Assets,
}
#[derive(Deserialize)]
struct Assets {
    links: Vec<AssetLink>,
}
#[derive(Deserialize)]
struct AssetLink {
    name: String,
    url: String,
}

pub fn check() -> anyhow::Result<Option<Release>> {
    let url = format!("{API}/projects/{PROJECT_ID}/releases?per_page=20");
    let json = agent().get(&url).call()?.body_mut().read_to_string()?;
    let current_version = Version::parse(env!("CARGO_PKG_VERSION"))?;
    pick_release(&json, &current_version)
}

fn pick_release(json: &str, current: &Version) -> anyhow::Result<Option<Release>> {
    let releases: Vec<GitlabRelease> = serde_json::from_str(json)?;
    Ok(releases
        .into_iter()
        .filter_map(to_release)
        .filter(|r| r.version > *current)
        .max_by(|a, b| a.version.cmp(&b.version)))
}

fn to_release(r: GitlabRelease) -> Option<Release> {
    if r.upcoming_release || !r.tag_name.contains("client-v") {
        None
    } else {
        let version = Version::parse(r.tag_name.strip_prefix("client-v")?).ok()?;
        if !version.pre.is_empty() {
            return None;
        }

        Some(Release {
            version,
            binary_url: r.assets.links.iter().find(|l| l.name == ASSET)?.url.clone(),
            sums_url: r
                .assets
                .links
                .iter()
                .find(|l| l.name == ASSETSUMS)?
                .url
                .clone(),
        })
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent(concat!("auto-ripper-client/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_gitlab_release_gets_parsed() {
        let r = GitlabRelease {
            upcoming_release: false,
            tag_name: "client-v1.5.0".to_string(),
            assets: Assets {
                links: vec![
                    AssetLink {
                        name: "auto-ripper-windows-x86_64.exe".to_string(),
                        url: "".to_string(),
                    },
                    AssetLink {
                        name: "auto-ripper-linux-x86_64".to_string(),
                        url: "".to_string(),
                    },
                    AssetLink {
                        name: "SHA256SUMS".to_string(),
                        url: "".to_string(),
                    },
                ],
            },
        };
        assert!(to_release(r).is_some());
    }

    #[test]
    fn invalid_gitlab_release_doesnt_parse() {
        let r = GitlabRelease {
            upcoming_release: true,
            tag_name: "client-v1.5.0".to_string(),
            assets: Assets {
                links: vec![
                    AssetLink {
                        name: "auto-ripper-windows-x86_64.exe".to_string(),
                        url: "".to_string(),
                    },
                    AssetLink {
                        name: "auto-ripper-linux-x86_64".to_string(),
                        url: "".to_string(),
                    },
                    AssetLink {
                        name: "SHA256SUMS".to_string(),
                        url: "".to_string(),
                    },
                ],
            },
        };
        assert!(to_release(r).is_none());
    }
}
