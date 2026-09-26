use std::fs::{read_dir, remove_dir_all, remove_file};
use std::path::{Path, PathBuf};

use anyhow::anyhow;
use log::{info, warn};
use shared::{ArchiveMetadata, read_meta_file};

use super::jellyfin::move_to_jellyfin;
use super::transcode::transcode_file;
use super::zip::extract_archive;

pub fn process(meta_path: PathBuf, archive_path: PathBuf) -> Result<(), anyhow::Error> {
    info!("Processing archive {}", archive_path.display());

    // Derived up front, independent of whether any step below succeeds, so
    // cleanup knows what to remove even if e.g. extract_archive itself fails.
    let stem = archive_path
        .file_stem()
        .ok_or_else(|| anyhow!("Archive path has no file stem"))?;
    let root = archive_path
        .parent()
        .and_then(|p| p.parent())
        .ok_or_else(|| anyhow!("Archive path has no grandparent directory"))?;
    let staging_dir = root.join("staging").join(stem);
    let delivery_dir = root.join("delivery").join(stem);

    let content = match run_pipeline(&meta_path, &archive_path, &staging_dir, &delivery_dir) {
        Ok(content) => content,
        Err(err) => {
            warn!("Processing failed, cleaning up artifacts: {err}");
            cleanup_artifacts(&staging_dir, &delivery_dir);
            return Err(err);
        }
    };

    info!("Archive {} fully processed", archive_path.display());

    info!("Removing unnecessary files");
    for (label, result) in [
        ("landing .meta", remove_file(&meta_path)),
        ("landing .zip", remove_file(&archive_path)),
        ("staging dir", remove_dir_all(&staging_dir)),
        ("delivery dir", remove_dir_all(&delivery_dir)),
    ] {
        if let Err(err) = result {
            warn!("Failed to clean up {label}: {err}");
        }
    }

    match content {
        ArchiveMetadata::Movie(m) => info!("Archived movie {} successfully!", m.title),
        ArchiveMetadata::Show(s) => info!("Archived show {} successfully!", s.title),
    }

    Ok(())
}

fn run_pipeline(
    meta_path: &PathBuf,
    archive_path: &PathBuf,
    staging_dir: &Path,
    delivery_dir: &Path,
) -> Result<ArchiveMetadata, anyhow::Error> {
    let content: ArchiveMetadata = read_meta_file(meta_path)?;

    extract_archive(archive_path)
        .map_err(|err| anyhow!("Unable to extract zip archive: {}", err))?;
    info!(
        "Extracted {} to {}",
        archive_path.display(),
        staging_dir.display()
    );

    let files = read_dir(staging_dir)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<Vec<PathBuf>, _>>()?
        .into_iter()
        .filter(|p| p.is_file())
        .collect::<Vec<_>>();

    if files.is_empty() {
        return Err(anyhow!(
            "No files found in extracted archive {}",
            staging_dir.display()
        ));
    }

    info!(
        "Transcoding {} file(s) from {}",
        files.len(),
        staging_dir.display()
    );
    for file in files {
        transcode_file(&file).map_err(|err| anyhow!("Unable to transcode file: {}", err))?;
    }

    move_to_jellyfin(content.clone(), delivery_dir.to_path_buf())
        .map_err(|err| anyhow!("Unable to move files into jellyfin: {}", err))?;

    Ok(content)
}

/// Best-effort: a failure to clean up an artifact doesn't change the fact
/// that processing already failed, so this never returns an error itself.
fn cleanup_artifacts(staging_dir: &Path, delivery_dir: &Path) {
    for dir in [staging_dir, delivery_dir] {
        if dir.exists() {
            if let Err(err) = remove_dir_all(dir) {
                warn!("Failed to remove {}: {}", dir.display(), err);
            }
        }
    }
}
