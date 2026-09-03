use anyhow::anyhow;
use log::{debug, error, info};
use std::fs::create_dir;
use std::process::Command;

use anyhow::Ok;

pub async fn make_mkv(folder_name: &String) -> Result<(), anyhow::Error> {
    info!("Creating mkv files");
    let output = get_command(folder_name)?.output()?;

    info!("makeMKV ran, checking results");
    match output.status.success() {
        true => {
            debug!("makeMKV was successfull");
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
fn get_command(folder_name: &String) -> Result<Command, anyhow::Error> {
    let Some(home_dir) = std::env::home_dir() else {
        return Err(anyhow!("Couldnt find Home directory"));
    };
    let output_path = home_dir.join("Videos").join("staging").join(folder_name);
    create_dir(&output_path)?;
    let mut cmd = Command::new("flatpak");
    // binary
    cmd.args(["run", "--command=makemkvcon", "com.makemkv.MakeMKV"]);
    // actual arguments
    cmd.args(["-r", "mkv", "disc:0", "all"]);
    cmd.arg(output_path);
    Ok(cmd)
}

#[cfg(target_os = "windows")]
fn get_command(folder_name: &String) -> Result<Command, anyhow::Error> {
    const MAKEMKV_PATH: &str = r"C:\Program Files (x86)\MakeMKV\makemkvcon64.exe";
    if !std::path::Path::new(MAKEMKV_PATH).exists() {
        return Err(anyhow!(
            "MakeMKV not found at {MAKEMKV_PATH} — is it installed?"
        ));
    }
    let Some(home_dir) = std::env::home_dir() else {
        return Err(anyhow!("Couldnt find Home directory"));
    };
    let output_path = home_dir.join("Videos").join("staging").join(folder_name);
    create_dir(&output_path)?;
    let mut cmd = Command::new(MAKEMKV_PATH);
    // actual arguments
    cmd.args(["-r", "mkv", "disc:0", "all"]);
    cmd.arg(output_path);
    Ok(cmd)
}
