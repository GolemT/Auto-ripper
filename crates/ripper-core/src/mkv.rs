use crate::RipperError;
use crate::error::Result;
use log::{debug, error, info, warn};
use std::collections::HashSet;
use std::fs::{create_dir_all, read_dir};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::progress::{ProgressHandle, Unit};

pub fn make_mkv(folder_path: &PathBuf, progress: &ProgressHandle) -> Result<()> {
    info!("Creating mkv files");
    create_dir_all(folder_path)?;
    debug!("Using staging directory: {}", folder_path.display());

    // A failed scan only costs the play-all filter, not the rip.
    let selection = match scan_titles(folder_path, progress) {
        Ok(titles) => select_titles(&titles),
        Err(e) => {
            warn!("Scanning the disc failed, ripping all titles: {e}");
            None
        }
    };
    match selection {
        None => run_makemkv(rip_command(folder_path, "all")?, progress)?,
        Some(ids) => {
            for (i, id) in ids.iter().enumerate() {
                info!("Ripping title {id} ({}/{})", i + 1, ids.len());
                run_makemkv(rip_command(folder_path, &id.to_string())?, progress)?;
            }
        }
    }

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
    Ok(())
}

/// Runs one `makemkvcon` rip to completion, streaming its progress.
fn run_makemkv(mut cmd: Command, progress: &ProgressHandle) -> Result<()> {
    // makemkv writes everything (progress and diagnostics) to stdout in robot mode
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    debug!("Running: {cmd:?}");
    progress.start("Ripping disc", Unit::Steps);
    let mut child = cmd.spawn()?;

    let Some(stdout) = child.stdout.take() else {
        return Err(RipperError::StdoutNotPiped);
    };
    let mut reader = BufReader::new(stdout);
    let messages = read_robot_output(&mut reader, progress);
    if messages.is_err() {
        // Don't leave a rip running in the background if we lost its output
        let _ = child.kill();
    }
    let status = child.wait()?;
    let messages = messages?;

    if status.success() {
        debug!("makeMKV was successfull");
        Ok(())
    } else {
        let messages = messages.join("\n");
        error!("makeMKV ran into an error: {messages}");
        Err(RipperError::MakeMkvFailed { messages })
    }
}

/// Lists the disc's titles via `makemkvcon info`, without ripping anything.
fn scan_titles(folder_path: &Path, progress: &ProgressHandle) -> Result<Vec<TitleInfo>> {
    let mut cmd = makemkvcon(folder_path)?;
    cmd.args(["-r", "info", "disc:0"]);
    cmd.stdin(Stdio::null()).stderr(Stdio::null());
    debug!("Running: {cmd:?}");
    progress.start("Scanning disc", Unit::Steps);
    let output = cmd.output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        let messages: Vec<&str> = text.lines().filter(|l| l.starts_with("MSG:")).collect();
        return Err(RipperError::MakeMkvFailed {
            messages: format!("makemkvcon info failed: {}", messages.join("\n")),
        });
    }
    let titles = parse_title_infos(&text);
    debug!("Disc has {} titles: {titles:?}", titles.len());
    Ok(titles)
}

#[derive(Debug, Clone, PartialEq, Default)]
struct TitleInfo {
    id: u32,
    /// `TINFO` attribute 11: size in bytes
    bytes: u64,
    /// `TINFO` attribute 26: the disc segments (clips/cells) the title plays
    segments: Vec<u32>,
}

/// Collects the `TINFO:<title>,<attribute>,<code>,"<value>"` lines of
/// `makemkvcon -r info` into one entry per title.
fn parse_title_infos(output: &str) -> Vec<TitleInfo> {
    let mut titles: Vec<TitleInfo> = Vec::new();
    for line in output.lines() {
        let Some(rest) = line.trim_end().strip_prefix("TINFO:") else {
            continue;
        };
        let mut fields = rest.splitn(4, ',');
        let (Some(id), Some(attribute), Some(_code), Some(value)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let (Ok(id), Ok(attribute)) = (id.parse::<u32>(), attribute.parse::<u32>()) else {
            continue;
        };
        let value = value.trim_matches('"');

        let index = match titles.iter().position(|t| t.id == id) {
            Some(index) => index,
            None => {
                titles.push(TitleInfo {
                    id,
                    ..Default::default()
                });
                titles.len() - 1
            }
        };
        match attribute {
            11 => titles[index].bytes = value.parse().unwrap_or(0),
            26 => titles[index].segments = parse_segments(value),
            _ => {}
        }
    }
    titles
}

/// `"8,9,10,11,19"`, also accepting ranges like `"1-3,5"`. Anything that
/// doesn't parse yields no segments, which keeps the title out of the
/// play-all detection entirely.
fn parse_segments(value: &str) -> Vec<u32> {
    let mut segments = Vec::new();
    for part in value.split(',') {
        let part = part.trim();
        let parsed = match part.split_once('-') {
            Some((from, to)) => match (from.parse::<u32>(), to.parse::<u32>()) {
                (Ok(from), Ok(to)) if from <= to => (from..=to).collect(),
                _ => return Vec::new(),
            },
            None => match part.parse::<u32>() {
                Ok(segment) => vec![segment],
                Err(_) => return Vec::new(),
            },
        };
        segments.extend(parsed);
    }
    segments
}

/// Title ids to rip, or `None` to rip everything as before. Only returns a
/// list when it actually leaves something out, so a disc without a
/// play-all title takes the exact same path as without the filter.
fn select_titles(titles: &[TitleInfo]) -> Option<Vec<u32>> {
    let play_all: Vec<u32> = titles
        .iter()
        .filter(|t| is_play_all(t, titles))
        .map(|t| t.id)
        .collect();
    if play_all.is_empty() {
        return None;
    }
    let keep: Vec<u32> = titles
        .iter()
        .map(|t| t.id)
        .filter(|id| !play_all.contains(id))
        .collect();
    if keep.is_empty() {
        return None;
    }
    info!("Skipping play-all titles {play_all:?}, ripping {keep:?}");
    Some(keep)
}

/// A "play all" title strings together episodes that also exist as titles
/// of their own. It's recognised by containing at least two other titles
/// completely, which don't overlap each other and make up at least half of
/// its size. Extra segments of its own (e.g. credits) don't matter.
///
/// An extended cut containing the theatrical one is not caught: that's only
/// one contained title.
fn is_play_all(title: &TitleInfo, all: &[TitleInfo]) -> bool {
    if title.segments.len() < 2 {
        return false;
    }
    let contained: Vec<&TitleInfo> = all
        .iter()
        .filter(|other| {
            other.id != title.id
                && !other.segments.is_empty()
                && other.segments.iter().all(|s| title.segments.contains(s))
        })
        .collect();
    if contained.len() < 2 {
        return false;
    }
    let mut seen = HashSet::new();
    let disjoint = contained
        .iter()
        .flat_map(|t| &t.segments)
        .all(|s| seen.insert(*s));
    let covered: u64 = contained.iter().map(|t| t.bytes).sum();
    disjoint && covered.saturating_mul(2) >= title.bytes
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

/// `makemkvcon -r --progress=-same mkv disc:0 <title> <folder>`, where
/// `title` is a title id or `all`.
fn rip_command(folder_path: &Path, title: &str) -> Result<Command> {
    let mut cmd = makemkvcon(folder_path)?;
    cmd.args(["-r", "--progress=-same", "mkv", "disc:0", title]);
    cmd.arg(folder_path);
    Ok(cmd)
}

// The makemkvcon binary itself, which is installed differently per OS.
#[cfg(target_os = "linux")]
fn makemkvcon(folder_path: &Path) -> Result<Command> {
    let mut cmd = Command::new("flatpak");
    cmd.args(["run", "--command=makemkvcon"]);
    // The flatpak sandbox can only write to xdg-videos by default; grant
    // access to the output folder, wherever staging is configured to be.
    cmd.arg(format!("--filesystem={}", folder_path.display()));
    cmd.arg("com.makemkv.MakeMKV");
    Ok(cmd)
}

#[cfg(target_os = "windows")]
fn makemkvcon(_folder_path: &Path) -> Result<Command> {
    const MAKEMKV_PATH: &str = r"C:\Program Files (x86)\MakeMKV\makemkvcon64.exe";
    if !Path::new(MAKEMKV_PATH).exists() {
        return Err(RipperError::Install {
            package: "makeMKV",
            detail: format!("MakeMKV not found at {} — is it installed?", MAKEMKV_PATH),
        });
    }
    Ok(Command::new(MAKEMKV_PATH))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Trimmed `makemkvcon -r info disc:0` of a real Blu-ray: four
    /// episodes (0-3), a short extra (4) and a play-all title (5) that plays
    /// the episodes' segments plus one of its own (19).
    const HELLSING_INFO: &str = r#"CINFO:1,6209,"Blu-ray disc"
TCOUNT:6
TINFO:0,9,0,"0:44:57"
TINFO:0,11,0,"10933874688"
TINFO:0,26,0,"8"
TINFO:0,27,0,"Hellsing Ultimate 5-8 Disc 1_t00.mkv"
TINFO:1,11,0,"10520635392"
TINFO:1,26,0,"9"
TINFO:2,11,0,"11471714304"
TINFO:2,26,0,"10"
TINFO:3,11,0,"12382568448"
TINFO:3,26,0,"11"
TINFO:4,11,0,"282028032"
TINFO:4,26,0,"47,20"
TINFO:5,9,0,"3:04:13"
TINFO:5,11,0,"45308977152"
TINFO:5,26,0,"8,9,10,11,19"
MSG:5011,0,0,"Operation successfully completed","Operation successfully completed"
"#;

    fn title(id: u32, bytes: u64, segments: &[u32]) -> TitleInfo {
        TitleInfo {
            id,
            bytes,
            segments: segments.to_vec(),
        }
    }

    #[test]
    fn parses_title_infos() {
        let titles = parse_title_infos(HELLSING_INFO);
        assert_eq!(titles.len(), 6);
        assert_eq!(titles[0], title(0, 10933874688, &[8]));
        assert_eq!(titles[5], title(5, 45308977152, &[8, 9, 10, 11, 19]));
    }

    #[test]
    fn parses_segment_ranges_and_rejects_garbage() {
        assert_eq!(parse_segments("1-3,5"), vec![1, 2, 3, 5]);
        assert_eq!(parse_segments("8"), vec![8]);
        assert!(parse_segments("(1),x").is_empty());
        assert!(parse_segments("5-3").is_empty());
    }

    #[test]
    fn skips_play_all_title_of_real_disc() {
        let titles = parse_title_infos(HELLSING_INFO);
        assert_eq!(select_titles(&titles), Some(vec![0, 1, 2, 3, 4]));
    }

    #[test]
    fn rips_everything_without_play_all() {
        let titles = [
            title(0, 100, &[1]),
            title(1, 100, &[2]),
            title(2, 5, &[3, 4]),
        ];
        assert_eq!(select_titles(&titles), None);
    }

    #[test]
    fn keeps_extended_cut_containing_theatrical_cut() {
        // theatrical = extended minus segment 3
        let titles = [
            title(0, 120, &[1, 2, 3, 4, 5]),
            title(1, 100, &[1, 2, 4, 5]),
        ];
        assert_eq!(select_titles(&titles), None);
    }

    #[test]
    fn keeps_title_whose_contained_parts_are_small() {
        // two short clips reused inside a long, different main feature
        let titles = [
            title(0, 1000, &[1, 2, 3, 4]),
            title(1, 10, &[1]),
            title(2, 10, &[2]),
        ];
        assert_eq!(select_titles(&titles), None);
    }

    #[test]
    fn no_segment_info_means_rip_everything() {
        let titles = [title(0, 100, &[]), title(1, 100, &[])];
        assert_eq!(select_titles(&titles), None);
    }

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

        let input = r#"PRGT:5018,1,"Heroic Tales of test"
PRGV:10,50,100
MSG:1005,0,1,"MakeMKV started","%1 started","MakeMKV"
DRV:0,2,999,1,"BD-RE","MY_DISC","/dev/sr0"
       "#;
        let mut lines = input.as_bytes();

        let result = read_robot_output(&mut lines, &progress_handle);
        assert!(result.is_ok());
        assert_eq!(
            progress_handle.snapshot().unwrap().label,
            "Heroic Tales of test"
        );
        assert_eq!(progress_handle.snapshot().unwrap().fraction, 0.5);
    }

    #[test]
    fn read_robot_output_returns_only_msg_lines() {
        let progress = ProgressHandle::default();
        let mut input =
            "PRGV:1,2,4\nMSG:1,0,0,\"first\"\nDRV:0,2,999\nMSG:2,0,0,\"second\"\n".as_bytes();

        let messages = read_robot_output(&mut input, &progress).unwrap();

        assert_eq!(messages, [r#"MSG:1,0,0,"first""#, r#"MSG:2,0,0,"second""#]);
    }

    #[test]
    fn read_robot_output_restarts_stage_only_on_new_title() {
        let progress = ProgressHandle::default();
        let mut same = "PRGT:1,0,\"Scanning\"\nPRGV:0,50,100\nPRGT:1,0,\"Scanning\"\n".as_bytes();
        read_robot_output(&mut same, &progress).unwrap();
        assert_eq!(progress.snapshot().unwrap().fraction, 0.5);

        let mut next = "PRGT:2,0,\"Saving\"\n".as_bytes();
        read_robot_output(&mut next, &progress).unwrap();
        let snapshot = progress.snapshot().unwrap();
        assert_eq!(snapshot.label, "Saving");
        assert_eq!(snapshot.fraction, 0.0);
    }

    #[test]
    fn read_robot_output_survives_invalid_utf8() {
        let progress = ProgressHandle::default();
        let mut input: &[u8] = b"PRGT:1,0,\"Saving\"\nMSG:1,0,0,\"Disc \xff\xfe\"\nPRGV:0,25,100\n";

        let messages = read_robot_output(&mut input, &progress).unwrap();

        assert_eq!(messages.len(), 1);
        assert!(messages[0].starts_with("MSG:1,0,0,\"Disc "));
        assert_eq!(progress.snapshot().unwrap().fraction, 0.25);
    }

    /// A stand-in for makemkvcon: prints robot-mode lines, then exits.
    #[cfg(unix)]
    fn fake_makemkv(script: &str) -> Command {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", script]);
        cmd
    }

    #[cfg(unix)]
    #[test]
    fn run_makemkv_reports_failure_messages_once() {
        let progress = ProgressHandle::default();
        let cmd = fake_makemkv(r#"echo 'MSG:5010,0,0,"Failed to open disc"'; exit 1"#);

        let err = run_makemkv(cmd, &progress).unwrap_err();

        let RipperError::MakeMkvFailed { messages } = &err else {
            panic!("expected MakeMkvFailed, got {err:?}");
        };
        assert_eq!(messages, r#"MSG:5010,0,0,"Failed to open disc""#);
        assert_eq!(err.to_string().matches("makemkvcon failed").count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn run_makemkv_succeeds_and_streams_progress() {
        let progress = ProgressHandle::default();
        let cmd = fake_makemkv(r#"echo 'PRGT:5018,0,"Saving"'; echo 'PRGV:0,30,100'"#);

        run_makemkv(cmd, &progress).unwrap();

        let snapshot = progress.snapshot().unwrap();
        assert_eq!(snapshot.label, "Saving");
        assert_eq!(snapshot.fraction, 0.3);
    }
}
