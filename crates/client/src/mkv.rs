use anyhow::anyhow;
use log::{debug, error, info};
use std::fs::{create_dir, read_dir};
use std::path::PathBuf;
use std::process::Command;

use anyhow::Ok;

pub async fn make_mkv(folder_path: &PathBuf) -> Result<(), anyhow::Error> {
    info!("Creating mkv files");
    let mut cmd = get_command(folder_path)?;
    debug!("Running: {cmd:?}");
    let output = cmd.output()?;

    info!("makeMKV ran, checking results");
    match output.status.success() {
        true => {
            debug!("makeMKV was successfull");
            let has_output = read_dir(folder_path)?.filter_map(|e| e.ok()).any(|e| {
                e.file_type().map(|t| t.is_file()).unwrap_or(false)
            });
            if !has_output {
                error!(
                    "makeMKV exited successfully but produced no files in {}",
                    folder_path.display()
                );
                return Err(anyhow!(
                    "makeMKV exited successfully but produced no files in {}",
                    folder_path.display()
                ));
            }
            return Ok(());
        }
        false => {
            // for some reason makemkv only uses stdout
            let stdout = String::from_utf8_lossy(&output.stdout);
            error!("makeMKV ran into an error: {stdout}");
            return Err(anyhow!("makemkvcon failed: {stdout}"));
        }
    }
}

// Get the mkv creation command based on the target os. Needed since we get different install methods
#[cfg(target_os = "linux")]
fn get_command(folder_name: &PathBuf) -> Result<Command, anyhow::Error> {
    create_dir(&folder_name)?;
    debug!("Created staging directory: {}", folder_name.display());
    let mut cmd = Command::new("flatpak");
    // binary
    cmd.args(["run", "--command=makemkvcon", "com.makemkv.MakeMKV"]);
    // actual arguments
    cmd.args(["-r", "mkv", "disc:0", "all"]);
    cmd.arg(folder_name);
    Ok(cmd)
}

#[cfg(target_os = "windows")]
fn get_command(folder_name: &PathBuf) -> Result<Command, anyhow::Error> {
    const MAKEMKV_PATH: &str = r"C:\Program Files (x86)\MakeMKV\makemkvcon64.exe";
    if !std::path::Path::new(MAKEMKV_PATH).exists() {
        return Err(anyhow!(
            "MakeMKV not found at {MAKEMKV_PATH} — is it installed?"
        ));
    }
    create_dir(&folder_name)?;
    debug!("Created staging directory: {}", folder_name.display());
    let mut cmd = Command::new(MAKEMKV_PATH);
    // actual arguments
    cmd.args(["-r", "mkv", "disc:0", "all"]);
    cmd.arg(folder_name);
    Ok(cmd)
}
