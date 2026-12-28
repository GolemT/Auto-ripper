use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, anyhow, bail};
use log::debug;

/// What decides whether one copy of a movie is better than another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
}

impl VideoInfo {
    fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

/// Every copy ends up as the same x265 CRF 18 encode, so what the source
/// disc brings — its resolution — is what makes one copy better than
/// another. A tie is not an improvement: the copy already in the library is
/// kept, so ripping the same disc twice never re-transcodes it.
pub fn is_better(new: VideoInfo, existing: VideoInfo) -> bool {
    new.pixels() > existing.pixels()
}

/// Reads the resolution of the first video stream with `ffprobe`.
pub fn probe(file: &Path) -> anyhow::Result<VideoInfo> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0",
        ])
        .arg(file)
        .stdin(Stdio::null())
        .output()
        .context("running ffprobe")?;
    if !output.status.success() {
        bail!(
            "ffprobe failed on {}: {}",
            file.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let info = parse_ffprobe(&String::from_utf8_lossy(&output.stdout))
        .with_context(|| format!("reading ffprobe output for {}", file.display()))?;
    debug!("{}: {}x{}", file.display(), info.width, info.height);
    Ok(info)
}

/// `width,height` as printed by `-of csv=p=0`, e.g. `1920,1080`.
fn parse_ffprobe(output: &str) -> anyhow::Result<VideoInfo> {
    let line = output
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .ok_or_else(|| anyhow!("no video stream found"))?;
    let mut fields = line.split(',').map(str::trim).filter(|f| !f.is_empty());
    match (fields.next(), fields.next()) {
        (Some(width), Some(height)) => Ok(VideoInfo {
            width: width.parse()?,
            height: height.parse()?,
        }),
        _ => bail!("unexpected ffprobe output {line:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DVD: VideoInfo = VideoInfo {
        width: 720,
        height: 576,
    };
    const BLU_RAY: VideoInfo = VideoInfo {
        width: 1920,
        height: 1080,
    };

    #[test]
    fn parses_ffprobe_output() {
        assert_eq!(parse_ffprobe("1920,1080\n").unwrap(), BLU_RAY);
        assert_eq!(parse_ffprobe("720,576,\n").unwrap(), DVD);
    }

    #[test]
    fn rejects_missing_or_garbled_output() {
        assert!(parse_ffprobe("").is_err());
        assert!(parse_ffprobe("1920\n").is_err());
        assert!(parse_ffprobe("wide,tall\n").is_err());
    }

    #[test]
    fn higher_resolution_is_better() {
        assert!(is_better(BLU_RAY, DVD));
        assert!(!is_better(DVD, BLU_RAY));
    }

    #[test]
    fn same_resolution_keeps_the_existing_copy() {
        assert!(!is_better(BLU_RAY, BLU_RAY));
    }
}
