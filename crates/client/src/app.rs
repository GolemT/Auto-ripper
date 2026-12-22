use eframe::egui;
use log::error;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use ripper_core::progress::ProgressHandle;
use ripper_core::{Job, Stage};

use crate::alert;
use crate::config::Config;
use crate::form::Form;
use crate::state::AppState;
use crate::worker;

pub struct App {
    pub form: Form,
    pub config: Config,
    pub output_path: PathBuf,
    pub status: Arc<Mutex<AppState>>,
    pub progress: ProgressHandle,
    pub worker: Option<std::thread::JoinHandle<()>>,
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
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

        egui::CentralPanel::default().show(ctx, |ui| {
            let busy = matches!(*self.status.lock().unwrap(), AppState::Running(_));
            // Also while the worker exists: it sets its final state just
            // before exiting, and without a repaint after that the finished
            // thread (and the alert above) would go unnoticed until the
            // mouse next moves over the window.
            if busy || self.worker.is_some() {
                ctx.request_repaint();
            }
            ui.heading("Movie Ripper");
            ui.separator();
            ui.add_enabled_ui(!busy, |ui| {
                self.form.render(ui);
                ui.separator();

                let can_start = self.form.parse().is_ok() && !busy;
                if ui
                    .add_enabled(can_start, egui::Button::new("Start Rip"))
                    .clicked()
                {
                    let folder_name = self.form.preview_folder_name();
                    let status = self.status.clone();
                    let progress = self.progress.clone();
                    let output = self.output_path.clone();
                    let ctx = ctx.clone();
                    // The server watches the landing folder for `<name>.zip.meta`,
                    // so it must be uploaded after (and named after) the zip.
                    let meta_file_name = format!("{folder_name}.zip.meta");
                    let meta_path = output.join(&meta_file_name);
                    let meta_remote = format!("{}/{}", self.config.remote_dir, meta_file_name);
                    let Ok(metadata) = self.form.parse() else {
                        // Starting the job without this function shouldnt really be possible so we can just return
                        return;
                    };

                    let job = Job::new(
                        folder_name,
                        output,
                        self.config.remote_dir.clone(),
                        self.config.server(),
                    );

                    *self.status.lock().unwrap() = AppState::Running(Stage::Rip);
                    self.progress.clear();
                    self.worker = Some(worker::spawn(
                        job,
                        metadata,
                        meta_path,
                        meta_remote,
                        status,
                        progress,
                        ctx,
                    ));
                }
                if busy {
                    ui.spinner();
                }
                ui.separator();
                let status = self.status.lock().unwrap();
                let text = format!("Status: {status}");
                match *status {
                    AppState::Done => {
                        ui.label(
                            egui::RichText::new(format!("✔ {text}"))
                                .color(egui::Color32::GREEN)
                                .strong(),
                        );
                    }
                    AppState::Error(_) => {
                        ui.label(
                            egui::RichText::new(format!("✖ {text}"))
                                .color(egui::Color32::RED)
                                .strong(),
                        );
                    }
                    _ => {
                        ui.label(text);
                    }
                }
            });

            // Outside the disabled block above so the bar isn't greyed out.
            // Only while busy: after Done/Error whatever is left is stale.
            if busy {
                if let Some(snapshot) = self.progress.snapshot() {
                    ui.label(&snapshot.label);
                    ui.add(egui::ProgressBar::new(snapshot.fraction).show_percentage());
                    ui.label(snapshot.summary());
                }
            }
        });
    }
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
