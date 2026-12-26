use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How far back the rate estimate looks. Long enough to smooth over short
/// stalls (drive seeks, network hiccups), short enough to follow a real,
/// lasting change in speed.
const RATE_WINDOW: Duration = Duration::from_secs(60);
/// Minimum spacing between rate samples. An upload calls `set` for every
/// 256 KiB chunk, which would otherwise grow the sample buffer needlessly.
const SAMPLE_INTERVAL: Duration = Duration::from_millis(250);
/// No ETA before this much of the stage has elapsed, a rate measured over
/// less is mostly noise. Kept short: the estimate refines itself anyway, and
/// a long wait just leaves the user with no number at all.
const MIN_ETA_SPAN: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq)]
pub enum Unit {
    /// `done`/`total` are byte counts, shown as sizes plus a transfer rate.
    Bytes,
    /// `done`/`total` are abstract steps (e.g. makemkv's 0..65536 scale),
    /// only the resulting percentage means anything.
    Steps,
}

struct Stage {
    label: String,
    unit: Unit,
    done: u64,
    total: u64,
    // (time, done) pairs covering roughly the last RATE_WINDOW
    samples: VecDeque<(Instant, u64)>,
}

/// Progress of the currently running long step (ripping, uploading).
///
/// Cheap to clone, all clones share the same state: the worker thread
/// writes via `start`/`set`, the GUI reads via `snapshot` every frame.
#[derive(Clone, Default)]
pub struct ProgressHandle {
    stage: Arc<Mutex<Option<Stage>>>,
}

pub struct Snapshot {
    pub label: String,
    pub fraction: f32,
    unit: Unit,
    done: u64,
    total: u64,
    rate: Option<f64>,
    eta: Option<Duration>,
}

impl ProgressHandle {
    /// Begins a new stage, discarding whatever was tracked before.
    pub fn start(&self, label: impl Into<String>, unit: Unit) {
        let mut samples = VecDeque::new();
        samples.push_back((Instant::now(), 0));
        *self.stage.lock().unwrap() = Some(Stage {
            label: label.into(),
            unit,
            done: 0,
            total: 0,
            samples,
        });
    }

    /// Reports the current position. No-op if no stage was started.
    pub fn set(&self, done: u64, total: u64) {
        if let Some(stage) = self.stage.lock().unwrap().as_mut() {
            stage.update(done, total, Instant::now());
        }
    }

    pub fn clear(&self) {
        *self.stage.lock().unwrap() = None;
    }

    pub fn snapshot(&self) -> Option<Snapshot> {
        self.stage
            .lock()
            .unwrap()
            .as_ref()
            .map(|stage| stage.snapshot(Instant::now()))
    }
}

impl Stage {
    fn update(&mut self, done: u64, total: u64, now: Instant) {
        self.total = total;
        self.done = done.min(total);

        let sample_due = self
            .samples
            .back()
            .is_none_or(|(t, _)| now.duration_since(*t) >= SAMPLE_INTERVAL);
        if sample_due {
            self.samples.push_back((now, self.done));
            while self.samples.len() > 2 && now.duration_since(self.samples[0].0) > RATE_WINDOW {
                self.samples.pop_front();
            }
        }
    }

    /// Units per second over the sample window. Measured up to `now` rather
    /// than up to the newest sample, so a stall (no `set` calls at all)
    /// makes the rate decay and the ETA grow instead of freezing.
    fn rate(&self, now: Instant) -> Option<f64> {
        let (first_time, first_done) = *self.samples.front()?;
        let span = now.duration_since(first_time);
        if span < MIN_ETA_SPAN {
            return None;
        }
        let rate = self.done.saturating_sub(first_done) as f64 / span.as_secs_f64();
        (rate > 0.0).then_some(rate)
    }

    fn snapshot(&self, now: Instant) -> Snapshot {
        let rate = self.rate(now);
        let fraction = if self.total == 0 {
            0.0
        } else {
            self.done as f32 / self.total as f32
        };
        let eta = rate
            .filter(|_| self.total > 0)
            .map(|r| Duration::from_secs_f64((self.total - self.done) as f64 / r));

        Snapshot {
            label: self.label.clone(),
            fraction,
            unit: self.unit,
            done: self.done,
            total: self.total,
            rate,
            eta,
        }
    }
}

impl Snapshot {
    /// One-line human readable summary, e.g.
    /// "12.3 GiB of 150.0 GiB · 4.2 MiB/s (35 Mbit/s) · about 9h 12m left"
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.unit == Unit::Bytes {
            parts.push(format!(
                "{} of {}",
                format_bytes(self.done),
                format_bytes(self.total)
            ));
            if let Some(rate) = self.rate {
                // Mbit/s as well, since that's the unit ISPs quote upload speeds in.
                parts.push(format!(
                    "{}/s ({:.0} Mbit/s)",
                    format_bytes(rate as u64),
                    rate * 8.0 / 1_000_000.0
                ));
            }
        }
        parts.push(match self.eta {
            Some(eta) => format!("about {} left", format_duration(eta)),
            None => "estimating time left…".to_string(),
        });
        parts.join(" · ")
    }
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while ((value * 10.0).round_ties_even() / 10.0) >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn format_duration(duration: Duration) -> String {
    let secs = duration.as_secs();
    let (h, m, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    if h > 0 {
        format!("{h}h {m:02}m")
    } else if m > 0 {
        format!("{m}m {s:02}s")
    } else {
        format!("{s}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eta_from_steady_rate() {
        let start = Instant::now();
        let mut stage = Stage {
            label: String::new(),
            unit: Unit::Bytes,
            done: 0,
            total: 1000,
            samples: VecDeque::from([(start, 0)]),
        };
        stage.update(100, 1000, start + Duration::from_secs(10));
        let snap = stage.snapshot(start + Duration::from_secs(10));
        // 10 units/s, 900 left
        assert_eq!(snap.eta, Some(Duration::from_secs(90)));
    }

    #[test]
    fn stall_decays_rate() {
        let start = Instant::now();
        let mut stage = Stage {
            label: String::new(),
            unit: Unit::Bytes,
            done: 0,
            total: 1000,
            samples: VecDeque::from([(start, 0)]),
        };
        stage.update(100, 1000, start + Duration::from_secs(10));
        let steady = stage.snapshot(start + Duration::from_secs(10)).eta.unwrap();
        let stalled = stage.snapshot(start + Duration::from_secs(40)).eta.unwrap();
        assert!(stalled > steady);
    }

    #[test]
    fn no_eta_too_early() {
        let handle = ProgressHandle::default();
        handle.start("x", Unit::Steps);
        handle.set(10, 100);
        assert!(handle.snapshot().unwrap().eta.is_none());
    }

    #[test]
    fn formatting() {
        assert_eq!(format_bytes(150 * 1024 * 1024 * 1024), "150.0 GiB");
        assert_eq!(format_duration(Duration::from_secs(33_120)), "9h 12m");
        assert_eq!(format_duration(Duration::from_secs(252)), "4m 12s");
    }

    #[test]
    fn format_bytes_minimal_value() {
        assert_eq!(format_bytes(0), "0 B");
    }

    #[test]
    fn format_bytes_maximal_value() {
        assert_eq!(format_bytes(u64::MAX), "16777216.0 TiB");
    }

    #[test]
    fn format_bytes_random_value() {
        assert_eq!(format_bytes(512), "512 B");
    }

    #[test]
    fn format_bytes_one_beneath_conversion_value_bytes() {
        assert_eq!(format_bytes(1023), "1023 B");
    }

    #[test]
    fn format_bytes_one_beneath_conversion_value_gigabytes() {
        assert_eq!(format_bytes(1023 * 1024 * 1024 * 1024), "1023.0 GiB");
    }

    #[test]
    fn format_bytes_exact_conversion_value() {
        assert_eq!(format_bytes(1024), "1.0 KiB");
    }

    #[test]
    fn format_bytes_rounds_to_mb() {
        assert_eq!(format_bytes(1048575), "1.0 MiB");
    }

    #[test]
    fn format_bytes_high_ceiling() {
        assert_eq!(format_bytes(1073217536), "1023.5 MiB");
    }

    #[test]
    fn format_bytes_doesnt_round_to_gb() {
        // Becomes 1023.94
        assert_eq!(format_bytes(1073689395), "1023.9 MiB");
    }

    #[test]
    fn format_bytes_tipping_point_for_rounding_up() {
        // Becomes 1023.95
        assert_eq!(format_bytes(1073689396), "1.0 GiB");
    }

    #[test]
    fn set_before_start_is_ignored() {
        let handle = ProgressHandle::default();
        handle.set(10, 100);
        assert!(handle.snapshot().is_none());
    }

    #[test]
    fn clear_removes_stage() {
        let handle = ProgressHandle::default();
        handle.start("x", Unit::Bytes);
        handle.clear();
        assert!(handle.snapshot().is_none());
    }

    #[test]
    fn done_beyond_total_is_clamped() {
        let handle = ProgressHandle::default();
        handle.start("x", Unit::Bytes);
        handle.set(150, 100);
        let snap = handle.snapshot().unwrap();
        assert_eq!(snap.done, 100);
        assert_eq!(snap.fraction, 1.0);
    }

    #[test]
    fn zero_total_gives_zero_fraction_and_no_eta() {
        let start = Instant::now();
        let mut stage = Stage {
            label: String::new(),
            unit: Unit::Bytes,
            done: 0,
            total: 0,
            samples: VecDeque::from([(start, 0)]),
        };
        stage.update(0, 0, start + Duration::from_secs(10));
        let snap = stage.snapshot(start + Duration::from_secs(10));
        assert_eq!(snap.fraction, 0.0);
        assert!(snap.eta.is_none());
    }
}
