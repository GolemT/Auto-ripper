use std::{
    fs::{create_dir_all, read_dir, rename},
    path::{Path, PathBuf},
};

use anyhow::anyhow;
use log::{debug, info};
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

            for source_file in files {
                if source_file == main_file {
                    let extension = source_file
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .ok_or_else(|| anyhow!("Source file has no extension"))?;
                    let target_file = target_dir.join(format!("{dir_name}.{extension}"));
                    debug!(
                        "Renaming main feature {} -> {}",
                        source_file.display(),
                        target_file.display()
                    );
                    rename(source_file, target_file)?;
                } else {
                    let file_name = source_file
                        .file_name()
                        .ok_or_else(|| anyhow!("Source path has no file name"))?;
                    let target_file = target_dir.join(file_name);
                    debug!(
                        "Renaming extra {} -> {}",
                        source_file.display(),
                        target_file.display()
                    );
                    rename(&source_file, target_file)?;
                }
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

            for entry in read_dir(&path)? {
                let source_file = entry?.path();
                if !source_file.is_file() {
                    continue;
                }

                let file_name = source_file
                    .file_name()
                    .ok_or_else(|| anyhow!("Source path has no file name"))?;
                let target_file = target_dir.join(file_name);
                debug!(
                    "Renaming {} -> {}",
                    source_file.display(),
                    target_file.display()
                );
                rename(&source_file, target_file)?;
            }
            info!("Show \"{}\" season {} delivered", s.title, s.season);
        }
    }

    Ok(())
}
