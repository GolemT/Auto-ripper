use crate::RipperError;
use crate::error::Result;
use log::{debug, error, info};
use std::fs::{create_dir, read_dir};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::progress::{ProgressHandle, Unit};

pub async fn make_mkv(folder_path: &PathBuf, progress: &ProgressHandle) -> Result<()> {
    info!("Creating mkv files");
    let mut cmd = get_command(folder_path)?;
    // makemkv writes everything (progress and diagnostics) to stdout in robot mode
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    debug!("Running: {cmd:?}");
    progress.start("Ripping disc", Unit::Steps);
    let mut child = cmd.spawn()?;

    let stdout = match child.stdout.take() {
        Some(x) => x,
        None => {
            return Err(RipperError::MakeMkvFailed {
                messages: "makemkv stdout was not piped".into(),
            });
        }
    };
    let mut reader: BufReader<std::process::ChildStdout> = BufReader::new(stdout);
    let messages = read_robot_output(&mut reader, progress);
    if messages.is_err() {
        // Don't leave a rip running in the background if we lost its output
        let _ = child.kill();
    }
    let status = child.wait()?;
    let messages = messages?;

    info!("makeMKV ran, checking results");
    match status.success() {
        true => {
            debug!("makeMKV was successfull");
            let has_output = read_dir(folder_path)?
                .filter_map(|e| e.ok())
                .any(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false));
            if !has_output {
                error!(
                    "makeMKV exited successfully but produced no files in {}",
                    folder_path.display()
                );
                return Err(RipperError::NoOutput {
                    path: folder_path.clone(),
                });
            }
            return Ok(());
        }
        false => {
            let messages = messages.join("\n");
            error!("makeMKV ran into an error: {messages}");
            return Err(RipperError::MakeMkvFailed {
                messages: format!("makemkvcon failed: {}", messages),
            });
        }
    }
}

/// Streams makemkv's robot-mode stdout until it exits, feeding `PRGV`
/// progress lines into `progress` and returning all `MSG` lines for error
/// reporting.
fn read_robot_output(buffer: &mut impl BufRead, progress: &ProgressHandle) -> Result<Vec<String>> {
    let mut messages = Vec::new();
    let mut stage_title = String::new();
    // Read raw bytes: disc/title names aren't guaranteed to be valid UTF-8
    let mut buf = Vec::new();
    while buffer.read_until(b'\n', &mut buf)? > 0 {
        let line = String::from_utf8_lossy(&buf);
        match parse_robot_line(line.trim_end()) {
            RobotLine::TotalTitle(title) => {
                // A new overall operation (e.g. scanning, then saving) restarts
                // makemkv's total counter, so it gets its own rate/ETA too.
                if title != stage_title {
                    debug!("makeMKV stage: {title}");
                    stage_title = title.to_string();
                    progress.start(title, Unit::Steps);
                }
            }
            RobotLine::Progress { total, max } => progress.set(total, max),
            RobotLine::Message(msg) => {
                debug!("makeMKV: {msg}");
                messages.push(msg.to_string());
            }
            RobotLine::Other => {}
        }
        buf.clear();
    }
    Ok(messages)
}

#[derive(Debug, PartialEq)]
enum RobotLine<'a> {
    /// `PRGT:code,id,"name"`: title of the overall operation
    TotalTitle(&'a str),
    /// `PRGV:current,total,max`: `current` is the sub-operation (single
    /// title), `total` the overall operation, both out of `max`
    Progress {
        total: u64,
        max: u64,
    },
    /// `MSG:code,flags,count,"message",...`
    Message(&'a str),
    Other,
}

fn parse_robot_line(line: &str) -> RobotLine<'_> {
    if let Some(rest) = line.strip_prefix("PRGT:") {
        if let Some(name) = rest.splitn(3, ',').nth(2) {
            return RobotLine::TotalTitle(name.trim_matches('"'));
        }
    } else if let Some(rest) = line.strip_prefix("PRGV:") {
        let mut fields = rest.split(',').map(|f| f.trim().parse::<u64>().ok());
        if let (Some(_), Some(Some(total)), Some(Some(max))) =
            (fields.next(), fields.next(), fields.next())
        {
            return RobotLine::Progress { total, max };
        }
    } else if line.starts_with("MSG:") {
        return RobotLine::Message(line);
    }
    RobotLine::Other
}

// Get the mkv creation command based on the target os. Needed since we get different install methods
#[cfg(target_os = "linux")]
fn get_command(folder_name: &PathBuf) -> Result<Command> {
    create_dir(&folder_name)?;
    debug!("Created staging directory: {}", folder_name.display());
    let mut cmd = Command::new("flatpak");
    // binary
    cmd.args(["run", "--command=makemkvcon", "com.makemkv.MakeMKV"]);
    // actual arguments
    cmd.args(["-r", "--progress=-same", "mkv", "disc:0", "all"]);
    cmd.arg(folder_name);
    Ok(cmd)
}

#[cfg(target_os = "windows")]
fn get_command(folder_name: &PathBuf) -> Result<Command> {
    const MAKEMKV_PATH: &str = r"C:\Program Files (x86)\MakeMKV\makemkvcon64.exe";
    if !std::path::Path::new(MAKEMKV_PATH).exists() {
        return Err(RipperError::Install {
            package: "makeMKV",
            detail: format!("MakeMKV not found at {} — is it installed?", MAKEMKV_PATH),
        });
    }
    create_dir(&folder_name)?;
    debug!("Created staging directory: {}", folder_name.display());
    let mut cmd = Command::new(MAKEMKV_PATH);
    // actual arguments
    cmd.args(["-r", "--progress=-same", "mkv", "disc:0", "all"]);
    cmd.arg(folder_name);
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_robot_lines() {
        assert_eq!(
            parse_robot_line(r#"PRGT:5018,0,"Saving to MKV file""#),
            RobotLine::TotalTitle("Saving to MKV file")
        );
        assert_eq!(
            parse_robot_line("PRGV:1200,3400,65536"),
            RobotLine::Progress {
                total: 3400,
                max: 65536
            }
        );
        assert_eq!(
            parse_robot_line(r#"MSG:5010,0,0,"Failed to open disc","Failed to open disc""#),
            RobotLine::Message(r#"MSG:5010,0,0,"Failed to open disc","Failed to open disc""#)
        );
        assert_eq!(parse_robot_line("PRGV:garbage"), RobotLine::Other);
        assert_eq!(
            parse_robot_line("DRV:0,2,999,1,\"BD-RE\""),
            RobotLine::Other
        );
    }

    #[test]
    fn read_robot_output_() {
        let progress_handle = ProgressHandle::default();

        let test_lines = [
            r#"PRGT:5018,1,"Heroic Tales of test""#,
            r#"MSG:1005,0,1,"MakeMKV started","%1 started","MakeMKV""#,
            r#"DRV:0,2,999,1,"BD-RE","MY_DISC","/dev/sr0""#,
            r#"PRGT:5018,0,"Saving to MKV file""#,
        ]
        .join(r#"PRGV:10,50,100"#);
        let mut lines = test_lines.as_bytes();

        let result = read_robot_output(&mut lines, &progress_handle);
        assert!(result.is_ok());
        assert_eq!(
            progress_handle.snapshot().unwrap().label,
            "Heroic Tales of test"
        );
        assert_eq!(progress_handle.snapshot().unwrap().fraction, 0.5);
    }
}
