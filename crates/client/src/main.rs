#![windows_subsystem = "windows"]

use eframe::egui;
use log::{error, info};
use shared::{ArchiveMetadata, ContentType, Movie, Show, create_meta_file, init_logging};
use std::fmt::Display;
use std::fs::create_dir;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

mod alert;
#[cfg(debug_assertions)]
mod demo;

use ripper_core::installer::setup;
use ripper_core::networking::{
    Server, send_data, start_connection_tailscale, stop_tailscale_connection,
};
use ripper_core::progress::ProgressHandle;
use ripper_core::{Job, Stage};

// Baked into the binary at compile time from the build environment — never read
// from a file or looked up at runtime. Set ADDRESS/PASSWORD/TS_KEY before `cargo build`.
const ADDRESS: &str = env!("ADDRESS");
const PASSWORD: &str = env!("PASSWORD");
const TS_KEY: &str = env!("TS_KEY");

const REMOTE_DIR: &str = "/home/jellyfin/landing";

fn main() -> eframe::Result<()> {
    let home_dir = std::env::home_dir().expect("Couldnt find Home directory");
    let output_path = home_dir.join("Videos").join("staging");
    if !output_path.exists() {
        create_dir(&output_path).expect("Failed to create staging directory");
    }
    init_logging(Some(&output_path)).expect("Logging initialisation errored");
    let demo = demo_mode();
    if demo {
        info!("Demo mode: skipping setup and tailscale");
    } else {
        setup().expect("setup failed");
        start_connection_tailscale(TS_KEY).expect("tailscale connection failed");
        info!("Setup and networking completed");
    }

    let run_result = eframe::run_native(
        "Movie Ripper",
        eframe::NativeOptions::default(),
        Box::new(|_cc| {
            Ok(Box::new(App {
                title: String::from(""),
                release_year: String::from(""),
                content_type: ContentType::Movie,
                season: String::from(""),
                disk: String::from(""),
                output_path,
                status: Arc::new(Mutex::new(AppState::Idle)),
                progress: ProgressHandle::default(),
                worker: None,
            }))
        }),
    );

    if !demo {
        if let Err(e) = stop_tailscale_connection() {
            error!("Failed to disconnect tailscale: {e}");
        }
    }

    run_result
}

/// See `demo.rs`. Always false in release builds, so the flag can't do
/// anything in a shipped binary.
fn demo_mode() -> bool {
    #[cfg(debug_assertions)]
    return demo::enabled();
    #[cfg(not(debug_assertions))]
    return false;
}

struct App {
    title: String,
    release_year: String,
    content_type: ContentType,
    season: String,
    disk: String,
    output_path: PathBuf,
    status: Arc<Mutex<AppState>>,
    progress: ProgressHandle,
    worker: Option<std::thread::JoinHandle<()>>,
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
                egui::Grid::new("input_grid")
                    .num_columns(2)
                    .spacing([10.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Title:");
                        ui.text_edit_singleline(&mut self.title);
                        ui.end_row();

                        ui.label("Release Year:");
                        ui.text_edit_singleline(&mut self.release_year);
                        ui.end_row();

                        ui.label("Type:");
                        ui.horizontal(|ui| {
                            ui.selectable_value(
                                &mut self.content_type,
                                ContentType::Movie,
                                "Movie",
                            );
                            ui.selectable_value(&mut self.content_type, ContentType::Show, "Show");
                        });
                        ui.end_row();

                        if self.content_type == ContentType::Show {
                            ui.label("Season:");
                            ui.text_edit_singleline(&mut self.season);
                            ui.end_row();
                            ui.label("Disk:");
                            ui.text_edit_singleline(&mut self.disk);
                            ui.end_row();
                        }
                    });

                ui.separator();

                let folder_name = self.preview_folder_name();

                ui.label(format!("Folder name: {folder_name}"));

                // collect validation problems
                let errors = self.validate();
                for err in &errors {
                    ui.colored_label(egui::Color32::RED, format!("⚠ {err}"));
                }

                ui.separator();

                let can_start = errors.is_empty() && !busy;
                if ui
                    .add_enabled(can_start, egui::Button::new("Start Rip"))
                    .clicked()
                {
                    *self.status.lock().unwrap() = AppState::Running(Stage::Rip);
                    self.progress.clear();

                    let status = self.status.clone();
                    let progress = self.progress.clone();
                    let output = self.output_path.clone();
                    let ctx = ctx.clone();
                    // The server watches the landing folder for `<name>.zip.meta`,
                    // so it must be uploaded after (and named after) the zip.
                    let meta_file_name = format!("{folder_name}.zip.meta");
                    let meta_path = output.join(&meta_file_name);
                    let meta_remote = format!("{REMOTE_DIR}/{meta_file_name}");

                    let job = Job::new(
                        folder_name,
                        output,
                        String::from(REMOTE_DIR),
                        Server::new(ADDRESS, "tech", PASSWORD, 22),
                    );

                    // `validate()` already guarantees these parse, since the button is
                    // disabled otherwise.
                    let metadata = match self.content_type {
                        ContentType::Movie => ArchiveMetadata::Movie(Movie {
                            title: self.title.clone(),
                            release_year: self
                                .release_year
                                .trim()
                                .parse()
                                .expect("validated by validate()"),
                        }),
                        ContentType::Show => ArchiveMetadata::Show(Show {
                            title: self.title.clone(),
                            release_year: self
                                .release_year
                                .trim()
                                .parse()
                                .expect("validated by validate()"),
                            season: self.season.trim().parse().expect("validated by validate()"),
                            disk: self.disk.trim().parse().expect("validated by validate()"),
                        }),
                    };

                    self.worker = Some(std::thread::spawn(move || {
                        #[cfg(debug_assertions)]
                        if demo::enabled() {
                            return demo::run(status, progress, ctx);
                        }

                        let rt = tokio::runtime::Runtime::new().unwrap();

                        info!("Starting Ripping");
                        let result = rt.block_on(job.run(&progress, |stage| {
                            *status.lock().unwrap() = AppState::Running(stage);
                            ctx.request_repaint();
                        }));
                        if let Err(e) = result {
                            let msg = error_chain(&e);
                            error!("{msg}");
                            *status.lock().unwrap() = AppState::Error(msg);
                            ctx.request_repaint();
                            return;
                        }

                        info!("Writing metadata file");
                        if let Err(e) = create_meta_file(&meta_path, &metadata) {
                            *status.lock().unwrap() =
                                AppState::Error(format!("Error writing metadata: {e}"));
                            error!("{e}");
                            return;
                        }

                        info!("Sending metadata file");
                        let result =
                            rt.block_on(send_data(&job.server, &meta_path, &meta_remote, &progress));

                        if let Err(e) = result {
                            let msg = format!("Error sending metadata: {}", error_chain(&e));
                            error!("{msg}");
                            *status.lock().unwrap() = AppState::Error(msg);
                            ctx.request_repaint();
                            return;
                        }
                        *status.lock().unwrap() = AppState::Done;
                        info!("Ripping Prozess finished successfully!");
                        ctx.request_repaint();
                    }));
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

impl App {
    /// Builds the staging folder name, e.g. "s_sherlock_2010_Disk1" or "m_inception_2010"
    fn preview_folder_name(&self) -> String {
        let slug = self.title.trim().to_lowercase().replace(' ', "_");
        match self.content_type {
            ContentType::Movie => format!("m_{slug}_{}", self.release_year.trim()),
            ContentType::Show => format!(
                "s_{slug}_{}_S{}_Disk{}",
                self.release_year.trim(),
                self.season.trim(),
                self.disk.trim()
            ),
        }
    }

    /// Returns a list of human-readable validation problems. Empty = ready to start.
    fn validate(&self) -> Vec<String> {
        let mut errors = Vec::new();

        if self.title.trim().is_empty() {
            errors.push("Title is empty".to_string());
        }

        if self.release_year.trim().is_empty() {
            errors.push("Release year is empty".to_string());
        } else if self.release_year.trim().parse::<i32>().is_err() {
            errors.push("Release year must be a number".to_string());
        }

        if self.content_type == ContentType::Show {
            if self.season.trim().is_empty() {
                errors.push("Season is empty".to_string());
            } else if self.season.trim().parse::<i32>().is_err() {
                errors.push("Season must be a number".to_string());
            }
            if self.disk.trim().is_empty() {
                errors.push("Disk is empty".to_string());
            } else if self.disk.trim().parse::<i32>().is_err() {
                errors.push("Disk must be a number".to_string());
            }
        }

        errors
    }
}

/// `RipperError`'s Display only shows the outermost message ("Send stage
/// failed"); the actual cause sits in its `source()` chain.
fn error_chain(e: &dyn std::error::Error) -> String {
    let mut msg = e.to_string();
    let mut source = e.source();
    while let Some(cause) = source {
        msg.push_str(&format!(": {cause}"));
        source = cause.source();
    }
    msg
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

enum AppState {
    Idle,
    Running(Stage),
    Done,
    Error(String),
}

impl Display for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AppState::Idle => write!(f, "Idle"),
            AppState::Running(Stage::Rip) => write!(f, "Ripping DvD"),
            AppState::Running(Stage::Zip) => write!(f, "Zipping up files"),
            AppState::Running(Stage::Send) => write!(f, "Sending data to remote"),
            AppState::Done => write!(f, "Done archiving data"),
            AppState::Error(msg) => write!(f, "Error Occured: {msg}"),
        }
    }
}
