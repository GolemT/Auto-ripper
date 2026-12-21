use std::path::PathBuf;

pub mod installer;
pub mod mkv;
pub mod networking;
pub mod progress;
pub mod zip;

use networking::Server;
use progress::ProgressHandle;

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

    pub async fn run_stage(&self, stage: Stage, progress: &ProgressHandle) -> anyhow::Result<()> {
        match stage {
            Stage::Rip => mkv::make_mkv(&self.rip_dir(), &progress).await?,
            Stage::Zip => zip::zip_folder(&self.rip_dir(), &self.zip_path(), &progress).await?,
            Stage::Send => {
                networking::send_data(&self.server, &self.zip_path(), &self.remote_dir, &progress)
                    .await?
            }
        };
        Ok(())
    }

    pub async fn run(
        &self,
        progress: &ProgressHandle,
        on_stage: impl Fn(Stage),
    ) -> anyhow::Result<()> {
        for stage in Stage::ALL {
            on_stage(stage);
            self.run_stage(stage, progress)
                .await
                .with_context(|| format!("{stage:?} failed"))?; // use anyhow::Context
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
