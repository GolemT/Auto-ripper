use crate::error;
use crate::error::RipperError;
#[cfg(target_os = "windows")]
use log::debug;
use log::{error, info};
use std::process::Command;

pub fn setup() -> error::Result<()> {
    info!("Starting with Setup");
    install_dependencies()?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn install_dependencies() -> error::Result<()> {
    if is_tailscale_installed() {
        info!("Tailscale already installed, skipping");
    } else {
        // `.status()` instead of `.output()`: the real install.sh calls `pkexec`
        // internally, which needs a real TTY to prompt for a password. `.output()`
        // pipes stdio and sudo can't ask for a password through a pipe.
        info!("Installing tailscale");
        let tailscale_status = Command::new("pkexec")
            .arg("sh")
            .arg("-c")
            .arg("curl -fsSL https://tailscale.com/install.sh | sh")
            .status()?;

        if !tailscale_status.success() {
            error!("Error installing tailscale: {tailscale_status}");
            return Err(RipperError::Install {
                package: "tailscale",
                detail: format!("Error installing tailscale ({})", tailscale_status),
            });
        }
    }

    grant_tailscale_operator()?;

    if is_makemkv_installed() {
        info!("MakeMKV already installed, skipping");
    } else {
        // --user: installs without needing root/polkit elevation at all.
        info!("Installing MakeMKV");
        let make_mkv_output = Command::new("flatpak")
            .args(["install", "--user", "-y", "flathub", "com.makemkv.MakeMKV"])
            .output()?;

        if !make_mkv_output.status.success() {
            let stderr = String::from_utf8_lossy(&make_mkv_output.stderr);
            error!("Error installing makeMKV: {stderr}");
            return Err(RipperError::Install {
                package: "makeMKV",
                detail: format!("Error installing makeMKV: {}", stderr),
            });
        }
    }

    Ok(())
}

// `tailscale up`/`down` normally need root because the control socket is
// root-owned. `set --operator=<user>` changes that once, permanently, so the
// app can run tailscale commands as the normal user afterwards — no sudo at
// runtime. Idempotent, so it's safe (and necessary) to call on every
// setup() run, including for installs that predate this.
#[cfg(target_os = "linux")]
fn grant_tailscale_operator() -> error::Result<()> {
    // Ask the OS, not `$USER` — that env var can be stale or overridden by
    // shell config and doesn't necessarily match who's actually running this.
    let whoami = Command::new("whoami").output()?;
    if !whoami.status.success() {
        return Err(RipperError::UnknownUser);
    }
    let user = String::from_utf8_lossy(&whoami.stdout).trim().to_string();
    info!("Granting {user} tailscale operator permissions");
    // `.status()`: needs a real TTY for sudo's password prompt.
    let args = ["tailscale", "set", &format!("--operator={user}")];
    let status = Command::new("pkexec").args(args).status()?;

    if !status.success() {
        error!("Failed to set tailscale operator: {status}");
        return Err(RipperError::Tailscale {
            args: args.join(" "),
            detail: "Failed to grant tailscale operator permissions".into(),
        });
    }

    Ok(())
}

// `tailscale version` only succeeds if the binary exists on PATH and runs.
// Command::output() returns an `Err` (not a failed status) if the binary
// can't be found at all, so both cases collapse to "not installed" via
// `unwrap_or(false)`.
#[cfg(target_os = "linux")]
fn is_tailscale_installed() -> bool {
    Command::new("tailscale")
        .arg("version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

// `flatpak info <app-id>` exits 0 only if that app is actually installed.
#[cfg(target_os = "linux")]
fn is_makemkv_installed() -> bool {
    Command::new("flatpak")
        .args(["info", "com.makemkv.MakeMKV"])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
fn install_dependencies() -> error::Result<()> {
    if is_tailscale_installed() {
        info!("Tailscale already installed, skipping");
    } else {
        let msi_path = std::env::temp_dir().join("tailscale-setup.msi");
        info!("Downloading tailscale installer to {}", msi_path.display());
        let download_status = Command::new("powershell")
            .args([
                "-Command",
                &format!(
                    "Invoke-WebRequest -Uri 'https://pkgs.tailscale.com/stable/tailscale-setup-latest-amd64.msi' -OutFile '{}'",
                    msi_path.display()
                ),
            ])
            .status()?;

        if !download_status.success() {
            error!("{download_status}");
            return Err(RipperError::Install {
                package: "tailscale",
                detail: "Tailscale download failed".into(),
            });
        }

        info!("Installing tailscale");
        let status = Command::new("powershell")
                .args([
                    "-Command",
                    &format!(
                        "Start-Process msiexec.exe -ArgumentList '/i \"{}\" /quiet /norestart' -Verb RunAs -Wait",
                        msi_path.display()
                    ),
                ])
                .status()?;

        if !status.success() {
            error!("{status}");
            return Err(RipperError::Install {
                package: "tailscale",
                detail: format!("Tailscale install failed: {}", status),
            });
        }

        debug!("Cleaning up installer at {}", msi_path.display());
        let _ = std::fs::remove_file(&msi_path);
    }

    if is_makemkv_installed() {
        info!("MakeMKV already installed, skipping");
    } else {
        info!("Installing MakeMKV");
        let make_mkv_output = Command::new("winget")
            .args(["install", "--id", "GuinpinSoft.MakeMKV", "-e"])
            .output()?;

        if !make_mkv_output.status.success() {
            let stderr = String::from_utf8_lossy(&make_mkv_output.stderr);
            error!("Error installing makeMKV: {stderr}");
            return Err(RipperError::Install {
                package: "makeMKV",
                detail: format!("makeMKV install failed: {}", stderr),
            });
        }
    }

    Ok(())
}

// We check for the installed binary directly rather than shelling out to
// `winget list` and parsing its output: winget's list output format isn't a
// stable contract to parse, and the known-path check doubles as the same
// existence check mkv.rs/tailscale networking code needs anyway. Downside:
// if either app is ever installed to a non-default location, this reports
// "not installed" and we try (and likely fail) to reinstall it — acceptable
// for now since our own installer is what controls the install path.
#[cfg(target_os = "windows")]
fn is_tailscale_installed() -> bool {
    std::path::Path::new(r"C:\Program Files\Tailscale\tailscale.exe").exists()
}

#[cfg(target_os = "windows")]
fn is_makemkv_installed() -> bool {
    std::path::Path::new(r"C:\Program Files (x86)\MakeMKV\makemkvcon64.exe").exists()
}
