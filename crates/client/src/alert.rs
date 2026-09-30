use eframe::egui;
use log::debug;
use std::process::{Command, Stdio};

/// Tells the user a run has ended, for when they walked away from a
/// multi-hour rip: flashes the window in the taskbar (until it is focused,
/// on Windows) and plays a system sound. Both are best-effort, a missing
/// sound player or unsupported window manager just means no alert.
pub fn run_finished(ctx: &egui::Context, success: bool) {
    let attention = if success {
        egui::UserAttentionType::Informational
    } else {
        egui::UserAttentionType::Critical
    };
    ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(attention));

    // Playback blocks until the sound ends, keep it off the GUI thread
    std::thread::spawn(move || {
        if !play_sound(success) {
            debug!("No sound player available, skipping audio alert");
        }
    });
}

// Sounds from the freedesktop sound theme, installed on nearly every desktop.
// paplay covers PulseAudio and PipeWire's pulse layer, pw-play bare PipeWire.
#[cfg(target_os = "linux")]
fn play_sound(success: bool) -> bool {
    let file = if success {
        "/usr/share/sounds/freedesktop/stereo/complete.oga"
    } else {
        "/usr/share/sounds/freedesktop/stereo/dialog-error.oga"
    };
    ["paplay", "pw-play"].iter().any(|player| {
        Command::new(player)
            .arg(file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

// PlaySync instead of SystemSounds.*.Play(): the latter returns immediately
// and powershell exiting can cut the sound off.
#[cfg(target_os = "windows")]
fn play_sound(success: bool) -> bool {
    use std::os::windows::process::CommandExt;
    // Don't flash a console window from our GUI-subsystem process
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let file = if success {
        r"C:\Windows\Media\tada.wav"
    } else {
        r"C:\Windows\Media\Windows Critical Stop.wav"
    };
    Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!("(New-Object Media.SoundPlayer '{file}').PlaySync()"),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
