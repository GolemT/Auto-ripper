use std::fs::File;
use std::path::{Path, PathBuf};

use anyhow::Context;
use log::{debug, info};
use zip::ZipArchive;

pub fn extract_archive(path: &PathBuf) -> Result<PathBuf, anyhow::Error> {
    let stem = path
        .file_stem()
        .context("Archive Path has no file extension")?;

    let target = path
        .parent()
        .and_then(Path::parent)
        .context("No parent directory")?
        .join("staging")
        .join(stem);

    info!("Extracting {} into {}", path.display(), target.display());
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    // zip >= 9 rejects entries that would escape `target` (absolute paths,
    // `..`, symlinks), which matters since uploads come in over the network.
    ZipArchive::new(file)?.extract(&target)?;
    debug!("Extraction finished: {}", target.display());

    Ok(target)
}
