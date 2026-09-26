use std::{
    fs::{create_dir_all, read_dir, rename},
    path::{Path, PathBuf},
};

use anyhow::anyhow;
use log::{debug, error, info, warn};
use shared::ArchiveMetadata;

const MOVIES_ROOT: &str = "/home/jellyfin/movies";
const SHOWS_ROOT: &str = "/home/jellyfin/shows";

/*
 * content: The Content to move, needed for the folder names
 * path: Path to the transcoded files. Is a directory
 */
pub fn move_to_jellyfin(content: ArchiveMetadata, path: PathBuf) -> Result<(), anyhow::Error> {
    match content {
        ArchiveMetadata::Movie(m) => {
            let dir_name = format!("{} ({})", m.title, m.release_year);
            let target_dir = Path::new(MOVIES_ROOT).join(&dir_name);
            let extras_dir = target_dir.join("extras");
            info!("Moving movie \"{dir_name}\" into {}", target_dir.display());
            create_dir_all(&target_dir)?;

            let files = read_dir(&path)?
                .map(|entry| entry.map(|e| e.path()))
                .collect::<Result<Vec<PathBuf>, _>>()?
                .into_iter()
                .filter(|p| p.is_file())
                .collect::<Vec<_>>();

            let main_file = files
                .iter()
                .max_by_key(|p| p.metadata().map(|m| m.len()).unwrap_or(0))
                .cloned()
                .ok_or_else(|| anyhow!("No files found in {}", path.display()))?;

            // (target, original source) for every rename that's succeeded so
            // far — if a later rename fails, these get reversed so a partial
            // move never leaves half a movie live in the library.
            let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
            let mut extras_dir_created = false;

            for source_file in &files {
                let target_file = if *source_file == main_file {
                    let extension = source_file
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .ok_or_else(|| anyhow!("Source file has no extension"))?;
                    target_dir.join(format!("{dir_name}.{extension}"))
                } else {
                    if !extras_dir_created {
                        create_dir_all(&extras_dir)?;
                        extras_dir_created = true;
                    }
                    let file_name = source_file
                        .file_name()
                        .ok_or_else(|| anyhow!("Source file has no file name"))?;
                    extras_dir.join(file_name)
                };

                debug!(
                    "Renaming {} -> {}",
                    source_file.display(),
                    target_file.display()
                );
                if let Err(err) = rename(&source_file, &target_file) {
                    rollback_moves(&moved);
                    return Err(anyhow!(
                        "Failed to move {} into Jellyfin library: {}",
                        source_file.display(),
                        err
                    ));
                }
                moved.push((target_file, source_file.clone()));
            }
            info!("Movie \"{dir_name}\" delivered");
        }
        ArchiveMetadata::Show(s) => {
            let target_dir = Path::new(SHOWS_ROOT)
                .join(&s.title)
                .join(format!("Season {:02}", s.season));
            info!(
                "Moving show \"{}\" season {} into {}",
                s.title,
                s.season,
                target_dir.display()
            );
            create_dir_all(&target_dir)?;

            let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();

            for entry in read_dir(&path)? {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(err) => {
                        rollback_moves(&moved);
                        return Err(anyhow!("Failed to read {}: {}", path.display(), err));
                    }
                };

                let source_file = entry.path();
                if !source_file.is_file() {
                    continue;
                }

                let file_name = match source_file.file_name() {
                    Some(file_name) => file_name,
                    None => {
                        rollback_moves(&moved);
                        return Err(anyhow!("Source path has no file name"));
                    }
                };
                let target_file = target_dir.join(file_name);

                debug!(
                    "Renaming {} -> {}",
                    source_file.display(),
                    target_file.display()
                );
                if let Err(err) = rename(&source_file, &target_file) {
                    rollback_moves(&moved);
                    return Err(anyhow!(
                        "Failed to move {} into Jellyfin library: {}",
                        source_file.display(),
                        err
                    ));
                }
                moved.push((target_file, source_file));
            }
            info!("Show \"{}\" season {} delivered", s.title, s.season);
        }
    }

    Ok(())
}

/// Best-effort: reverses already-successful renames (newest first) after a
/// later one fails, so a partial move never leaves files split between the
/// source directory and the Jellyfin library. A failure here is logged, not
/// propagated — the caller is already handling the original error.
fn rollback_moves(moved: &[(PathBuf, PathBuf)]) {
    for (target, original_source) in moved.iter().rev() {
        warn!(
            "Rolling back move: {} -> {}",
            target.display(),
            original_source.display()
        );
        if let Err(err) = rename(target, original_source) {
            error!(
                "Failed to roll back {} -> {}: {}",
                target.display(),
                original_source.display(),
                err
            );
        }
    }
}
