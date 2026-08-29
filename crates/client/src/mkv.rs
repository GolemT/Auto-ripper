use anyhow::anyhow;
use std::process::Command;

use anyhow::Ok;

pub fn make_mkv() -> Result<(), anyhow::Error> {
    dbg!("Creating mkv files");
    let output = get_command()
        .args(["-r", "mkv", "disc:0", "all", "~/Videos/staging"])
        .output()?;

    dbg!("makeMKV ran, checking results");
    match output.status.success() {
        true => return Ok(()),
        false => {
            let stdout = String::from_utf8_lossy(&output.stderr);
            dbg!("makeMKV ran into an error");
            return Err(anyhow!("makemkvcon failed: {stdout}"));
        }
    }
}

// Get the mkv creation command based on the target os. Needed since we get different install methods
#[cfg(target_os = "linux")]
fn get_command() -> Command {
    let mut cmd = Command::new("flatpak");
    cmd.args(["run", "--command=makemkvcon", "com.makemkv.MakeMKV"]);
    cmd
}

#[cfg(target_os = "windows")]
fn get_command() -> Command {
    Command::new("makemkvcon")
}
