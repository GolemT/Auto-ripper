use std::path::PathBuf;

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
            Stage::Rip => mkv::make_mkv(&self.rip_dir(), progress).await?,
            Stage::Zip => zip::zip_folder(&self.rip_dir(), &self.zip_path(), progress).await?,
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
