use std::fs::{remove_dir_all, remove_file};
use std::path::{Path, PathBuf};

use anyhow::anyhow;
use log::{info, warn};
use shared::{ArchiveMetadata, Movie, read_meta_file};

use crate::limit::Limit;

use super::jellyfin::{Library, files_in, largest, main_file};
use super::probe::{is_better, probe};
use super::sanitize::sanitize_metadata;
use super::transcode::transcode_file;
use super::zip::extract_archive;

/// How a successfully processed archive ended. Either way its sources are
/// deleted afterwards.
enum Outcome {
    Delivered(ArchiveMetadata),
    /// A movie that was already in the library in at least the same quality.
    Discarded(Movie),
}

pub fn process(
    meta_path: PathBuf,
    archive_path: PathBuf,
    encodes: &Limit,
) -> Result<(), anyhow::Error> {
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

    let library = Library::default();
    let outcome = match run_pipeline(
        &meta_path,
        &archive_path,
        &staging_dir,
        &delivery_dir,
        &library,
        encodes,
    ) {
        Ok(outcome) => outcome,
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
    ] {
        if let Err(err) = result {
            warn!("Failed to clean up {label}: {err}");
        }
    }
    cleanup_artifacts(&staging_dir, &delivery_dir);

    match outcome {
        Outcome::Delivered(ArchiveMetadata::Movie(m)) => {
            info!("Archived movie {} successfully!", m.title)
        }
        Outcome::Delivered(ArchiveMetadata::Show(s)) => {
            info!("Archived show {} successfully!", s.title)
        }
        Outcome::Discarded(m) => info!(
            "Discarded movie {}: the library already has it in the same or better quality",
            m.title
        ),
    }

    Ok(())
}

fn run_pipeline(
    meta_path: &Path,
    archive_path: &PathBuf,
    staging_dir: &Path,
    delivery_dir: &Path,
    library: &Library,
    encodes: &Limit,
) -> Result<Outcome, anyhow::Error> {
    // The only place the title gets sanitized; everything below uses this.
    let content = sanitize_metadata(read_meta_file(meta_path)?)?;

    extract_archive(archive_path)
        .map_err(|err| anyhow!("Unable to extract zip archive: {}", err))?;
    info!(
        "Extracted {} to {}",
        archive_path.display(),
        staging_dir.display()
    );

    let files = files_in(staging_dir)?;
    if files.is_empty() {
        return Err(anyhow!(
            "No files found in extracted archive {}",
            staging_dir.display()
        ));
    }

    // Duplicates are decided here, before transcoding: that's what takes
    // hours, and a duplicate that's dropped anyway shouldn't cost them.
    let replace = match &content {
        ArchiveMetadata::Movie(movie) => match library.existing_movie(movie)? {
            None => None,
            Some(existing) if replaces(&existing, &files)? => Some(existing),
            Some(_) => return Ok(Outcome::Discarded(movie.clone())),
        },
        ArchiveMetadata::Show(show) => {
            library.check_show_collisions(show, &files)?;
            None
        }
    };

    info!(
        "Transcoding {} file(s) from {}",
        files.len(),
        staging_dir.display()
    );
    for file in &files {
        let _permit = encodes.acquire();
        transcode_file(file).map_err(|err| anyhow!("Unable to transcode file: {}", err))?;
    }

    match &content {
        ArchiveMetadata::Movie(movie) => {
            library.deliver_movie(movie, delivery_dir, replace.as_deref())
        }
        ArchiveMetadata::Show(show) => library.deliver_show(show, delivery_dir),
    }
    .map_err(|err| anyhow!("Unable to move files into jellyfin: {}", err))?;

    Ok(Outcome::Delivered(content))
}

/// Whether the new rip (its largest file, as for delivery) should replace
/// the copy in `existing`. A copy that can't be read, or has no video at
/// all, is always replaced; a new rip that can't be read is an error.
fn replaces(existing: &Path, new_files: &[PathBuf]) -> anyhow::Result<bool> {
    let new_main = largest(new_files)?.ok_or_else(|| anyhow!("No files to compare"))?;
    let new = probe(&new_main)?;

    let Some(old_main) = main_file(existing)? else {
        warn!("{} has no movie file, replacing it", existing.display());
        return Ok(true);
    };
    let old = match probe(&old_main) {
        Ok(old) => old,
        Err(err) => {
            warn!("Can't read {}, replacing it: {err:#}", old_main.display());
            return Ok(true);
        }
    };

    let better = is_better(new, old);
    info!(
        "{} is already in the library at {}x{}; new rip is {}x{}: {}",
        existing.display(),
        old.width,
        old.height,
        new.width,
        new.height,
        if better {
            "replacing it"
        } else {
            "keeping the existing copy"
        }
    );
    Ok(better)
}

/// Best-effort: a failure to clean up an artifact doesn't change the outcome
/// of the run, so this never returns an error itself.
fn cleanup_artifacts(staging_dir: &Path, delivery_dir: &Path) {
    for dir in [staging_dir, delivery_dir] {
        if dir.exists()
            && let Err(err) = remove_dir_all(dir)
        {
            warn!("Failed to remove {}: {}", dir.display(), err);
        }
    }
}
