//! Debug builds only: fakes the rip/zip/upload steps so the GUI (progress
//! bars, ETAs, state transitions) can be checked without a disc drive,
//! MakeMKV, Tailscale or the server. Enabled via `AUTO_RIPPER_DEMO=1`, or
//! `AUTO_RIPPER_DEMO=error` to have the upload fail halfway through.
//!
//! Durations are compressed to seconds, so the displayed speeds are
//! unrealistically high. Only the visuals are meant to be representative.

use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::Duration;

use eframe::egui;
use log::info;

use crate::state::AppState;
use crate::update::Release;
use ripper_core::Stage;
use ripper_core::progress::{ProgressHandle, Unit};

const TICK: Duration = Duration::from_millis(100);
const GIB: u64 = 1024 * 1024 * 1024;
// makemkv's PRGV scale
const MAKEMKV_MAX: u64 = 65536;

pub fn enabled() -> bool {
    std::env::var_os("AUTO_RIPPER_DEMO").is_some()
}

fn should_fail() -> bool {
    std::env::var("AUTO_RIPPER_DEMO").is_ok_and(|v| v == "error")
}

/// Runs in place of the real worker thread body.
pub fn run(status: Arc<Mutex<AppState>>, progress: ProgressHandle, ctx: egui::Context) {
    info!("Demo mode: simulating rip");
    // makemkv reports a short scan phase before the actual rip
    simulate(
        &progress,
        "Opening DVD disc",
        Unit::Steps,
        MAKEMKV_MAX,
        4,
        Hiccup::None,
    );
    simulate(
        &progress,
        "Saving to MKV file",
        Unit::Steps,
        MAKEMKV_MAX,
        25,
        Hiccup::None,
    );

    *status.lock().unwrap() = AppState::Running(Stage::Zip);
    ctx.request_repaint();
    simulate(
        &progress,
        "Zipping files",
        Unit::Bytes,
        38 * GIB,
        20,
        Hiccup::None,
    );

    *status.lock().unwrap() = AppState::Running(Stage::Send);
    ctx.request_repaint();
    let hiccup = if should_fail() {
        Hiccup::AbortAt(0.6)
    } else {
        // shows the ETA growing while nothing arrives
        Hiccup::StallAt(0.5)
    };
    let label = "Uploading m_demo_2024.zip";
    if !simulate(&progress, label, Unit::Bytes, 38 * GIB, 30, hiccup) {
        *status.lock().unwrap() =
            AppState::Error("Error during send: demo mode simulated failure".to_string());
        ctx.request_repaint();
        return;
    }
    // the real .meta upload reports no progress, see main.rs
    sleep(Duration::from_secs(1));

    *status.lock().unwrap() = AppState::Done;
    ctx.request_repaint();
    info!("Demo mode: done");
}

enum Hiccup {
    None,
    /// Pause for 8s at this fraction without reporting anything, like a
    /// stuck network connection would.
    StallAt(f64),
    /// Give up at this fraction.
    AbortAt(f64),
}

/// Stands in for the GitLab check: always finds the next minor version.
pub fn check_update() -> anyhow::Result<Option<Release>> {
    info!("Demo mode: simulating update check");
    sleep(Duration::from_secs(1));
    let mut version = semver::Version::parse(env!("CARGO_PKG_VERSION"))?;
    version.minor += 1;
    version.patch = 0;
    Ok(Some(Release::demo(version)))
}

/// Stands in for download, checksum and swap. Replaces nothing; with
/// `AUTO_RIPPER_DEMO=error` it fails like a checksum mismatch would.
pub fn install_update(release: &Release) -> anyhow::Result<()> {
    info!("Demo mode: simulating update to v{}", release.version());
    sleep(Duration::from_secs(3));
    if should_fail() {
        anyhow::bail!("Checksum mismatch (demo mode simulated failure)");
    }
    Ok(())
}

/// Advances a fresh stage from 0 to `total` over roughly `seconds`, with a
/// bit of speed wobble. Returns false if aborted by the hiccup.
fn simulate(
    progress: &ProgressHandle,
    label: &str,
    unit: Unit,
    total: u64,
    seconds: u64,
    hiccup: Hiccup,
) -> bool {
    progress.start(label, unit);
    let steps = (Duration::from_secs(seconds).as_millis() / TICK.as_millis()) as u64;
    let mut stalled = false;
    for i in 1..=steps {
        let base = i as f64 / steps as f64;
        match hiccup {
            Hiccup::StallAt(at) if !stalled && base >= at => {
                stalled = true;
                sleep(Duration::from_secs(8));
            }
            Hiccup::AbortAt(at) if base >= at => return false,
            _ => {}
        }
        // Speed varies +-50% so the readout isn't perfectly flat. Its
        // derivative stays positive, so progress never goes backwards.
        let fraction = (base + 0.5 * (40.0 * base).sin() / 40.0).clamp(0.0, 1.0);
        progress.set((total as f64 * fraction) as u64, total);
        sleep(TICK);
    }
    progress.set(total, total);
    true
}
