use std::path::{Path, PathBuf};

use anyhow::Context;
use zip_extensions::zip_extract::zip_extract;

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

    zip_extract(path, &target)?;
    Ok(target)
}
