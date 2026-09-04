use anyhow::anyhow;
use log::{error, info};
use std::process::Command;

pub fn setup() -> Result<(), anyhow::Error> {
    info!("Starting with Setup");
    install_dependencies()?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn install_dependencies() -> Result<(), anyhow::Error> {
    if is_tailscale_installed() {
        info!("Tailscale already installed, skipping");
    } else {
        // `.status()` instead of `.output()`: the real install.sh calls `sudo`
        // internally, which needs a real TTY to prompt for a password. `.output()`
        // pipes stdio and sudo can't ask for a password through a pipe.
        let tailscale_output = Command::new("sh")
            .arg("-c")
            .arg("curl -fsSL https://tailscale.com/install.sh | sh")
            .output()?;

        if !tailscale_output.status.success() {
            let stderr = String::from_utf8_lossy(&tailscale_output.stderr);
            error!("Error Installing tailscale: {stderr}");
            return Err(anyhow!(
                "Error installing tailscale (exit code {:?})",
                stderr
            ));
        }
    }

    if is_makemkv_installed() {
        info!("MakeMKV already installed, skipping");
    } else {
        // --user: installs without needing root/polkit elevation at all.
        let make_mkv_output = Command::new("flatpak")
            .args(["install", "--user", "-y", "flathub", "com.makemkv.MakeMKV"])
            .output()?;

        if !make_mkv_output.status.success() {
            let stderr = String::from_utf8_lossy(&make_mkv_output.stderr);
            error!("Error installing makeMKV: {stderr}");
            return Err(anyhow!("Error installing makeMKV: {stderr}"));
        }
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
fn install_dependencies() -> Result<(), anyhow::Error> {
    if is_tailscale_installed() {
        info!("Tailscale already installed, skipping");
    } else {
        let msi_path = std::env::temp_dir().join("tailscale-setup.msi");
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
            return Err(anyhow!("Tailscale download failed"));
        }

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
            return Err(anyhow!("Tailscale install failed"));
        }

        let _ = std::fs::remove_file(&msi_path);
    }

    if is_makemkv_installed() {
        info!("MakeMKV already installed, skipping");
    } else {
        let make_mkv_output = Command::new("winget")
            .args(["install", "--id", "GuinpinSoft.MakeMKV", "-e"])
            .output()?;

        if !make_mkv_output.status.success() {
            let stderr = String::from_utf8_lossy(&make_mkv_output.stderr);
            error!("Error installing makeMKV: {stderr}");
            return Err(anyhow!("Error installing makeMKV: {stderr}"));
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
