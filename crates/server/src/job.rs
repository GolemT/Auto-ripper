use anyhow::anyhow;
use log::{debug, error, info, warn};
use std::collections::HashSet;
use std::fs::rename;
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::{limit::Limit, processing::process};
use shared::take_captured_logs;

pub struct Shared {
    pub active: Mutex<HashSet<PathBuf>>,
    pub encodes: Limit,
}

struct Claim {
    shared: Arc<Shared>,
    archive: PathBuf,
}

impl Claim {
    pub fn new(shared: &Arc<Shared>, archive: PathBuf) -> Option<Self> {
        match shared.active.lock().unwrap().insert(archive.clone()) {
            true => Some(Self {
                shared: shared.to_owned(),
                archive,
            }),
            false => None,
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.shared.active.lock().unwrap().remove(&self.archive);
    }
}

fn catch_panic<T>(work: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    match std::panic::catch_unwind(AssertUnwindSafe(work)) {
        Ok(result) => result,
        Err(payload) => Err(anyhow!("job panicked: {}", panic_message(&payload))),
    }
}

fn panic_message(payload: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        s.to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic".to_string()
    }
}

pub fn spawn_job(shared: &Arc<Shared>, meta_path: PathBuf) -> std::io::Result<()> {
    let archive_path = meta_path.with_extension("");
    let Some(claim) = Claim::new(shared, archive_path.clone()) else {
        debug!("creating new claim failed");
        return Ok(());
    };
    let Some(stem) = archive_path.file_name().and_then(|s| s.to_str()) else {
        warn!(
            "Skipping stale artifact with non-utf8 name: {}",
            archive_path.display()
        );
        return Ok(());
    };
    let shared = Arc::clone(shared);
    std::thread::Builder::new()
        .name(format!("job-{}", stem))
        .spawn(move || {
            let _claim = claim;
            match catch_panic(|| process(meta_path.clone(), archive_path.clone(), &shared.encodes))
            {
                Ok(()) => info!("Archive {} processed successfully", meta_path.display()),
                Err(err) => {
                    error!(
                        "Error processing archive {}: {}",
                        archive_path.display(),
                        err
                    );
                    let logs = take_captured_logs();
                    if let Err(err) = move_to_unresolved(archive_path, meta_path.clone(), logs) {
                        error!("Error moving files to unresolved folder: {}", err)
                    }
                }
            };
        })?;
    Ok(())
}

fn move_to_unresolved(
    zip_file: PathBuf,
    meta_file: PathBuf,
    logs: Vec<String>,
) -> Result<(), anyhow::Error> {
    let target = PathBuf::from("/home/jellyfin/unresolved/");

    let zip_name = zip_file
        .file_name()
        .ok_or_else(|| anyhow!("Zip path {} has no file name", zip_file.display()))?;
    rename(&zip_file, target.join(zip_name))?;

    let meta_name = meta_file
        .file_name()
        .ok_or_else(|| anyhow!("Meta path {} has no file name", meta_file.display()))?;
    rename(&meta_file, target.join(meta_name))?;

    if !logs.is_empty() {
        let stem = zip_file
            .file_stem()
            .ok_or_else(|| anyhow!("Zip path {} has no file stem", zip_file.display()))?;
        let log_path = target.join(format!("{}.log", stem.to_string_lossy()));
        if let Err(err) = std::fs::write(&log_path, logs.join("\n")) {
            warn!("Failed to write run log to {}: {}", log_path.display(), err);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared() -> Arc<Shared> {
        Arc::new(Shared {
            active: Mutex::default(),
            encodes: Limit::new(1),
        })
    }

    #[test]
    fn claim_is_exclusive() {
        let path = PathBuf::new();
        let shared = shared();
        let claim_1 = Claim::new(&shared, path.clone());
        let claim_2 = Claim::new(&shared, path);

        assert!(claim_1.is_some());
        assert!(claim_2.is_none());
    }

    #[test]
    fn dropped_claim_can_be_taken_again() {
        let path = PathBuf::new();
        let shared = shared();
        let claim_1 = Claim::new(&shared, path.clone());
        drop(claim_1);
        let claim_2 = Claim::new(&shared, path);

        assert!(claim_2.is_some());
    }

    #[test]
    fn claims_for_different_archives_are_independent() {
        let path = PathBuf::new().join("landing").join("a.zip");
        let path_2 = PathBuf::new().join("landing").join("b.zip");
        let shared = shared();
        let claim_1 = Claim::new(&shared, path);
        let claim_2 = Claim::new(&shared, path_2);

        assert!(claim_1.is_some());
        assert!(claim_2.is_some());
    }

    #[test]
    fn catch_panic_passes_results_through() {
        assert_eq!(catch_panic(|| Ok(5)).unwrap(), 5);

        let err = catch_panic::<()>(|| Err(anyhow!("x"))).unwrap_err();
        assert_eq!(err.to_string(), "x");
    }

    #[test]
    fn catch_panic_turns_panics_into_errors() {
        // A panic with a plain literal carries a `&str` ...
        let err = catch_panic::<()>(|| panic!("boom")).unwrap_err();
        assert_eq!(err.to_string(), "job panicked: boom");

        // ... one with formatting arguments carries a `String`.
        let code = 42;
        let err = catch_panic::<()>(|| panic!("boom {code}")).unwrap_err();
        assert_eq!(err.to_string(), "job panicked: boom 42");
    }
}
