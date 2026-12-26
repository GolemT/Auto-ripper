use log::{debug, warn};
use std::io;
use std::path::{Component, Path, PathBuf};

pub mod error;
pub mod installer;
pub mod mkv;
pub mod networking;
pub mod progress;
pub mod zip;

use networking::Server;
use progress::ProgressHandle;

pub use self::error::{Result, RipperError};
pub use self::zip::zip_folder;

pub struct Job {
    pub name: String,
    pub output_dir: PathBuf,
    pub remote_dir: String,
    pub server: Server,
}

impl Job {
    pub fn new(name: String, output_dir: PathBuf, remote_dir: String, server: Server) -> Self {
        Self {
            name,
            output_dir,
            remote_dir,
            server,
        }
    }

    fn rip_dir(&self) -> PathBuf {
        self.output_dir.join(&self.name)
    }

    fn zip_path(&self) -> PathBuf {
        self.output_dir.join(format!("{}.zip", self.name))
    }

    /// Local metadata file. The server watches for `<name>.zip.meta`, so the
    /// name must stay in step with the archive's.
    pub fn meta_path(&self) -> PathBuf {
        self.output_dir.join(format!("{}.zip.meta", self.name))
    }

    /// Full remote file path of the metadata file.
    pub fn remote_meta_path(&self) -> String {
        format!("{}.meta", self.remote_zip_path())
    }

    /// Full remote file path of the uploaded archive; `remote_dir` is only the folder.
    fn remote_zip_path(&self) -> String {
        format!(
            "{}/{}.zip",
            self.remote_dir.trim_end_matches('/'),
            self.name
        )
    }

    pub async fn run_stage(&self, stage: Stage, progress: &ProgressHandle) -> error::Result<()> {
        match stage {
            Stage::Rip => mkv::make_mkv(&self.rip_dir(), progress)?,
            Stage::Zip => zip::zip_folder(&self.rip_dir(), &self.zip_path(), progress)?,
            Stage::Send => {
                networking::send_data(
                    &self.server,
                    &self.zip_path(),
                    &self.remote_zip_path(),
                    progress,
                )
                .await?
            }
        };
        Ok(())
    }

    pub async fn run(
        &self,
        progress: &ProgressHandle,
        on_stage: impl Fn(Stage),
    ) -> error::Result<()> {
        self.prepare()?;
        for stage in Stage::ALL {
            on_stage(stage);
            self.run_stage(stage, progress)
                .await
                .map_err(|e| RipperError::Stage {
                    stage,
                    source: Box::new(e),
                })?;
        }
        Ok(())
    }

    /// Gives a run a clean slate: whatever an earlier, failed run with the
    /// same name left behind (MKVs, archive, metadata) is removed first, so
    /// it can neither block the rip nor end up in the new archive.
    fn prepare(&self) -> error::Result<()> {
        // Everything below gets deleted, so the name must not be able to
        // point anywhere but a direct child of `output_dir`.
        if !is_single_folder_name(&self.name) {
            return Err(RipperError::InvalidJobName {
                name: self.name.clone(),
            });
        }
        for path in self.local_artifacts() {
            if remove_if_exists(&path)? {
                debug!("Removed leftover {}", path.display());
            }
        }
        std::fs::create_dir_all(self.rip_dir())?;
        Ok(())
    }

    /// Removes this job's local files after a successful run. Best effort:
    /// the data already reached the server, so a failure here only logs.
    pub fn cleanup(&self) {
        if !is_single_folder_name(&self.name) {
            warn!("Not cleaning up job with invalid name {:?}", self.name);
            return;
        }
        for path in self.local_artifacts() {
            if let Err(e) = remove_if_exists(&path) {
                warn!("Failed to remove {}: {e}", path.display());
            }
        }
    }

    fn local_artifacts(&self) -> [PathBuf; 3] {
        [self.rip_dir(), self.zip_path(), self.meta_path()]
    }
}

/// True if `name` is exactly one plain path component, i.e. no separators,
/// no `..`/`.`, not absolute and not empty.
fn is_single_folder_name(name: &str) -> bool {
    let mut components = Path::new(name).components();
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    )
}

/// Deletes a file or a whole directory. Returns whether anything was there.
fn remove_if_exists(path: &Path) -> io::Result<bool> {
    let result = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    result.map(|()| true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Rip,
    Zip,
    Send,
}

impl Stage {
    // helper function so we can easily iterate over each stage
    pub const ALL: [Stage; 3] = [Stage::Rip, Stage::Zip, Stage::Send];
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn job(output_dir: &Path, name: &str) -> Job {
        Job::new(
            name.to_string(),
            output_dir.to_path_buf(),
            "/remote".to_string(),
            Server::new(
                "localhost",
                "user",
                "password",
                22,
                "SHA256:47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU"
                    .parse()
                    .unwrap(),
            ),
        )
    }

    #[test]
    fn single_folder_names() {
        assert!(is_single_folder_name("m_inception_2010"));
        assert!(!is_single_folder_name(""));
        assert!(!is_single_folder_name(".."));
        assert!(!is_single_folder_name("."));
        assert!(!is_single_folder_name("a/b"));
        assert!(!is_single_folder_name("../escape"));
        assert!(!is_single_folder_name("/etc"));
    }

    #[test]
    fn prepare_replaces_leftovers_of_a_failed_run() {
        let tmp = tempfile::tempdir().unwrap();
        let job = job(tmp.path(), "m_test_2024");
        fs::create_dir_all(job.rip_dir()).unwrap();
        fs::write(job.rip_dir().join("old_t00.mkv"), b"stale").unwrap();
        fs::write(job.zip_path(), b"stale").unwrap();
        fs::write(job.meta_path(), b"stale").unwrap();

        job.prepare().unwrap();

        assert!(job.rip_dir().is_dir());
        assert_eq!(fs::read_dir(job.rip_dir()).unwrap().count(), 0);
        assert!(!job.zip_path().exists());
        assert!(!job.meta_path().exists());
    }

    #[test]
    fn prepare_rejects_names_outside_output_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let output = tmp.path().join("staging");
        fs::create_dir_all(&output).unwrap();
        let sibling = tmp.path().join("keep.txt");
        fs::write(&sibling, b"keep").unwrap();

        let result = job(&output, "..").prepare();

        assert!(matches!(result, Err(RipperError::InvalidJobName { .. })));
        assert!(sibling.exists());
    }

    #[test]
    fn cleanup_removes_all_local_artifacts() {
        let tmp = tempfile::tempdir().unwrap();
        let job = job(tmp.path(), "m_test_2024");
        fs::create_dir_all(job.rip_dir()).unwrap();
        fs::write(job.rip_dir().join("t00.mkv"), b"movie").unwrap();
        fs::write(job.zip_path(), b"zip").unwrap();
        fs::write(job.meta_path(), b"{}").unwrap();

        job.cleanup();

        assert!(!job.rip_dir().exists());
        assert!(!job.zip_path().exists());
        assert!(!job.meta_path().exists());
        assert!(tmp.path().exists());
    }

    #[tokio::test]
    async fn run_rejects_invalid_name_before_any_stage() {
        let tmp = tempfile::tempdir().unwrap();
        let job = job(tmp.path(), "../escape");
        let stage_started = std::cell::Cell::new(false);

        let result = job
            .run(&ProgressHandle::default(), |_| stage_started.set(true))
            .await;

        assert!(matches!(result, Err(RipperError::InvalidJobName { .. })));
        assert!(!stage_started.get());
    }

    #[test]
    fn remove_if_exists_reports_missing_path() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(!remove_if_exists(&tmp.path().join("nothing")).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn remove_if_exists_removes_symlink_not_its_target() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("target");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("keep.mkv"), b"keep").unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        assert!(remove_if_exists(&link).unwrap());

        assert!(fs::symlink_metadata(&link).is_err());
        assert!(target.join("keep.mkv").exists());
    }

    #[test]
    fn remote_paths_match_server_expectations() {
        let job = job(Path::new("/staging"), "m_test_2024");
        assert_eq!(job.remote_zip_path(), "/remote/m_test_2024.zip");
        assert_eq!(job.remote_meta_path(), "/remote/m_test_2024.zip.meta");
    }
}
