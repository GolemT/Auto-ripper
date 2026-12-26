use eframe::egui::{self, Context, RichText};
use log::error;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use ripper_core::progress::ProgressHandle;
use ripper_core::{Job, Stage};

use crate::alert;
use crate::config::Config;
use crate::form::{self, Form};
use crate::state::AppState;
use crate::theme::{self, Tone, icon, palette};
use crate::worker;

pub struct Dashboard {
    pub config: Config,
    pub form: Form,
    pub output_path: PathBuf,
    pub status: Arc<Mutex<AppState>>,
    pub progress: ProgressHandle,
    pub worker: Option<std::thread::JoinHandle<()>>,
    /// The stage the current or last run got to, so a failure can be shown
    /// on the step it happened in.
    last_stage: Option<Stage>,
}

impl Dashboard {
    pub fn new(config: Config, output_path: PathBuf) -> Self {
        Self {
            config,
            output_path,
            form: Form::default(),
            status: Arc::new(Mutex::new(AppState::Idle)),
            progress: ProgressHandle::default(),
            worker: None,
            last_stage: None,
        }
    }

    /// A rip is running, or its worker hasn't been collected yet.
    pub fn is_busy(&self) -> bool {
        self.worker.is_some() || matches!(*self.status.lock().unwrap(), AppState::Running(_))
    }

    pub fn render(&mut self, ui: &mut egui::Ui, ctx: &Context) {
        if self.worker.as_ref().is_some_and(|h| h.is_finished()) {
            // unwrap: we just confirmed `worker` is `Some` above
            if let Err(panic_payload) = self.worker.take().unwrap().join() {
                let msg = panic_message(&panic_payload);
                error!("Worker thread panicked: {msg}");
                *self.status.lock().unwrap() =
                    AppState::Error(format!("Ripping process crashed: {msg}"));
            }
            // Here rather than in the worker: it has a return per failure
            // point, while every run, even a panicking one, ends up here once.
            let success = matches!(*self.status.lock().unwrap(), AppState::Done);
            alert::run_finished(ctx, success);
        }

        let busy = matches!(*self.status.lock().unwrap(), AppState::Running(_));
        // Also while the worker exists: it sets its final state just
        // before exiting, and without a repaint after that the finished
        // thread (and the alert above) would go unnoticed until the
        // mouse next moves over the window.
        if busy || self.worker.is_some() {
            ctx.request_repaint();
        }

        // The run uses what the form said at its start; editing it mid-rip
        // would only make the form disagree with what runs.
        // The toggle edits a copy: header and body can't both borrow the form.
        let mut content_type = self.form.content_type;
        let form = &mut self.form;
        theme::card_with(
            ui,
            icon::DISC,
            "Disc",
            |ui| {
                ui.add_enabled_ui(!busy, |ui| form::type_toggle(ui, &mut content_type));
            },
            |ui| {
                ui.add_enabled_ui(!busy, |ui| form.render(ui));
            },
        );
        self.form.content_type = content_type;

        let can_start = self.form.parse().is_ok() && !busy;
        let label = if busy {
            "Rip in progress…"
        } else {
            "Start rip"
        };
        let start = theme::primary_button(ui, can_start, icon::PLAY, label).on_disabled_hover_text(
            if busy {
                "Wait for the current rip to finish"
            } else {
                "Fill in the details above first"
            },
        );
        if start.clicked() {
            self.last_stage = None;
            let folder_name = self.form.preview_folder_name();
            let status = self.status.clone();
            let progress = self.progress.clone();
            let output = self.output_path.clone();
            let ctx = ctx.clone();
            let Ok(metadata) = self.form.parse() else {
                // Starting the job without this function shouldnt really be possible so we can just return
                return;
            };

            let server = match self.config.server() {
                Ok(server) => server,
                Err(e) => {
                    *self.status.lock().unwrap() = AppState::Error(format!("{e:#}"));
                    return;
                }
            };
            let job = Job::new(folder_name, output, self.config.remote_dir.clone(), server);

            *self.status.lock().unwrap() = AppState::Running(Stage::Rip);
            self.progress.clear();
            self.worker = Some(worker::spawn(job, metadata, status, progress, ctx));
        }

        theme::card(ui, icon::LAYERS, "Pipeline", |ui| self.render_status(ui));
    }

    fn render_status(&mut self, ui: &mut egui::Ui) {
        let status = self.status.lock().unwrap();
        if let AppState::Running(stage) = *status {
            self.last_stage = Some(stage);
        }

        ui.horizontal_wrapped(|ui| {
            for (i, stage) in Stage::ALL.into_iter().enumerate() {
                if i > 0 {
                    ui.label(RichText::new("──").color(palette::BORDER_HOVER));
                }
                step_chip(ui, stage, step_state(stage, &status, self.last_stage));
            }
        });

        match &*status {
            AppState::Idle => {
                theme::hint(
                    ui,
                    "Insert a disc, fill in the details and start a rip. \
                     It is ripped, zipped and uploaded to the server.",
                );
            }
            AppState::Running(_) => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(16.0).color(palette::BLUE));
                    ui.label(RichText::new(status.to_string()).color(palette::TEXT));
                });
                // Only while busy: after Done/Error whatever is left is stale.
                if let Some(snapshot) = self.progress.snapshot() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&snapshot.label).color(palette::SUBTEXT));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.0}%", snapshot.fraction * 100.0))
                                    .family(theme::bold())
                                    .color(palette::BLUE),
                            );
                        });
                    });
                    theme::progress_bar(
                        ui,
                        ui.make_persistent_id(("progress", &snapshot.label)),
                        snapshot.fraction,
                    );
                    ui.label(
                        RichText::new(snapshot.summary())
                            .color(palette::MUTED)
                            .size(12.5),
                    );
                }
            }
            AppState::Done => {
                theme::notice(
                    ui,
                    Tone::Success,
                    "Done: the archive is on the server and local files were removed.",
                );
            }
            AppState::Error(msg) => theme::notice(ui, Tone::Error, msg),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum StepState {
    Pending,
    Active,
    Done,
    Failed,
}

/// Where `stage` stands, given the run's status and the stage it last
/// reached (which, after an error, is the one that failed).
fn step_state(stage: Stage, status: &AppState, last_stage: Option<Stage>) -> StepState {
    let index = |s: Stage| Stage::ALL.iter().position(|&x| x == s);
    let relative_to =
        |current: Stage, at_current: StepState| match index(stage).cmp(&index(current)) {
            std::cmp::Ordering::Less => StepState::Done,
            std::cmp::Ordering::Equal => at_current,
            std::cmp::Ordering::Greater => StepState::Pending,
        };
    match status {
        AppState::Idle => StepState::Pending,
        AppState::Done => StepState::Done,
        AppState::Running(current) => relative_to(*current, StepState::Active),
        AppState::Error(_) => match last_stage {
            Some(current) => relative_to(current, StepState::Failed),
            // Failed before the first stage started, e.g. a broken config
            None => StepState::Pending,
        },
    }
}

fn step_chip(ui: &mut egui::Ui, stage: Stage, state: StepState) {
    let (stage_icon, name) = match stage {
        Stage::Rip => (icon::DISC, "Rip"),
        Stage::Zip => (icon::ZIP, "Zip"),
        Stage::Send => (icon::UPLOAD, "Upload"),
    };
    let (text_icon, color, fill, stroke) = match state {
        StepState::Pending => (stage_icon, palette::MUTED, palette::SUNKEN, palette::BORDER),
        StepState::Active => {
            // A slow pulse on the outline, so the running step stands out.
            let time = ui.input(|i| i.time) as f32;
            let pulse = 0.5 + 0.5 * (time * 3.0).sin();
            let stroke = palette::BORDER.lerp_to_gamma(palette::BLUE, pulse);
            (stage_icon, palette::BLUE, palette::SELECTION, stroke)
        }
        StepState::Done => (
            icon::CHECK,
            palette::GREEN,
            palette::GREEN.gamma_multiply(0.1),
            palette::GREEN.gamma_multiply(0.4),
        ),
        StepState::Failed => (
            icon::ERROR,
            palette::RED,
            palette::RED.gamma_multiply(0.1),
            palette::RED.gamma_multiply(0.5),
        ),
    };
    theme::chip(ui, &format!("{text_icon}  {name}"), color, fill, stroke);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn states(status: &AppState, last_stage: Option<Stage>) -> Vec<StepState> {
        Stage::ALL
            .into_iter()
            .map(|stage| step_state(stage, status, last_stage))
            .collect()
    }

    #[test]
    fn running_marks_earlier_steps_done() {
        use StepState::*;
        let status = AppState::Running(Stage::Zip);
        assert_eq!(states(&status, Some(Stage::Zip)), [Done, Active, Pending]);
    }

    #[test]
    fn error_marks_the_last_reached_step_failed() {
        use StepState::*;
        let status = AppState::Error("boom".into());
        assert_eq!(states(&status, Some(Stage::Send)), [Done, Done, Failed]);
    }

    #[test]
    fn error_before_any_stage_leaves_all_pending() {
        use StepState::*;
        let status = AppState::Error("bad config".into());
        assert_eq!(states(&status, None), [Pending, Pending, Pending]);
    }

    #[test]
    fn idle_and_done() {
        use StepState::*;
        assert_eq!(states(&AppState::Idle, None), [Pending; 3]);
        assert_eq!(states(&AppState::Done, Some(Stage::Send)), [Done; 3]);
    }
}
