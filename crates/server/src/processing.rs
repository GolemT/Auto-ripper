use std::{fs::read_dir, path::PathBuf};

use anyhow::anyhow;
use shared::{ArchiveMetadata, read_meta_file};

use super::jellyfin::move_to_jellyfin;
use super::transcode::transcode_file;
use super::zip::extract_archive;

pub fn process(meta_path: PathBuf, archive_path: PathBuf) -> Result<(), anyhow::Error> {
    let content: ArchiveMetadata = read_meta_file(&meta_path)?;
    // TODO: revert changes on failure
    let extracted_archive = extract_archive(&archive_path).map_err(|err| {
        return anyhow!("Unable to extract zip archive: {}", err);
    })?;

    let files = read_dir(&extracted_archive)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<Vec<PathBuf>, _>>()?
        .into_iter()
        .filter(|p| p.is_file())
        .collect::<Vec<_>>();

    for file in files {
        transcode_file(&file).map_err(|err| {
            return anyhow!("Unable to transcode file: {}", err);
        })?;
    }

    // transcode_file writes each file to .../delivery/<archive_name>/<file_name> —
    // rebuild that same directory (not a file) from extracted_archive so
    // move_to_jellyfin gets the whole batch.
    let archive_name = extracted_archive
        .file_name()
        .ok_or_else(|| anyhow!("Extracted archive path has no name"))?;

    let delivery_dir = extracted_archive
        .parent()
        .and_then(|p| p.parent())
        .ok_or_else(|| anyhow!("Extracted archive path has no grandparent directory"))?
        .join("delivery")
        .join(archive_name);

    move_to_jellyfin(content, delivery_dir).map_err(|err| {
        return anyhow!("Unable to move files into jellyfin: {}", err);
    })?;

    Ok(())
}
