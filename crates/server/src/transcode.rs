use std::{
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::anyhow;

pub fn transcode_file(file: &PathBuf) -> Result<PathBuf, anyhow::Error> {
    let source = file
        .to_str()
        .ok_or_else(|| anyhow!("Cant transform sourcepath into string"))?;

    let file_name = file
        .file_name()
        .ok_or_else(|| anyhow!("Source path has no file name"))?;

    // e.g. .../staging/movie1/A0_00.mkv -> archive_dir = .../staging/movie1
    let archive_dir = file
        .parent()
        .ok_or_else(|| anyhow!("Source path has no parent directory"))?;

    let archive_name = archive_dir
        .file_name()
        .ok_or_else(|| anyhow!("Archive directory has no name"))?;

    let target_dir = archive_dir
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| anyhow!("Source path has no grandparent directory"))?
        .join("delivery")
        .join(archive_name);

    std::fs::create_dir_all(&target_dir)?;

    let target = target_dir.join(file_name);

    let target_str = target
        .to_str()
        .ok_or_else(|| anyhow!("Cant transform targetpath into string"))?;

    let status = Command::new("ffmpeg")
        .args([
            "-i",
            source,
            "-map",
            "0",
            "-c:v",
            "libx265",
            "-preset",
            "slow",
            "-crf",
            "18",
            "-c:a",
            "copy",
            "-c:s",
            "copy",
            "-map_chapters",
            "0",
            "-map_metadata",
            "0",
            target_str,
        ])
        .status()?;

    if !status.success() {
        return Err(anyhow!("ffmpeg exited with status {status}"));
    }

    Ok(target)
}
