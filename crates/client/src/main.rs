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
use ripper_core::mkv::make_mkv;
use ripper_core::networking::{
    Connection, send_data, start_connection_tailscale, stop_connection_tailscale,
};
use ripper_core::progress::ProgressHandle;
use ripper_core::zip::zip_folder;

// Baked into the binary at compile time from the build environment — never read
// from a file or looked up at runtime. Set ADDRESS/PASSWORD/TS_KEY before `cargo build`.
const ADDRESS: &str = env!("ADDRESS");
const PASSWORD: &str = env!("PASSWORD");
const TS_KEY: &str = env!("TS_KEY");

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
        if let Err(e) = stop_connection_tailscale() {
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
            let busy = matches!(
                *self.status.lock().unwrap(),
                AppState::Ripping | AppState::Zipping | AppState::Sending
            );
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
                    *self.status.lock().unwrap() = AppState::Ripping;
                    self.progress.clear();

                    let folder_name_for_ripping = folder_name.clone();
                    let status = self.status.clone();
                    let progress = self.progress.clone();
                    let output = self.output_path.clone();
                    let ctx = ctx.clone();
                    let mut conn = Connection::new(ADDRESS, "tech", PASSWORD, 22);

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
                        let result =
                            rt.block_on(make_mkv(&output.join(folder_name_for_ripping), &progress));

                        match result {
                            Ok(_) => *status.lock().unwrap() = AppState::Zipping,
                            Err(e) => {
                                *status.lock().unwrap() =
                                    AppState::Error(format!("Error during ripping: {e}"));
                                error!("{e}");
                                return;
                            }
                        };

                        info!("Ripping done!");
                        ctx.request_repaint();

                        info!("Starting zipping");
                        let folder_name_for_zip = folder_name.clone();
                        let result =
                            rt.block_on(zip_folder(folder_name_for_zip, output, &progress));

                        let zip_path = match result {
                            Ok(path) => {
                                *status.lock().unwrap() = AppState::Sending;
                                path
                            }
                            Err(e) => {
                                *status.lock().unwrap() =
                                    AppState::Error(format!("Error during zipping: {e})"));
                                error!("{e}");
                                return;
                            }
                        };
                        ctx.request_repaint();
                        info!("Zipping done!");

                        // Derived from zip_path before it gets moved into `conn` below.
                        let meta_path = {
                            let mut meta_os = zip_path.clone().into_os_string();
                            meta_os.push(".meta");
                            PathBuf::from(meta_os)
                        };

                        info!("Starting Sending!");
                        let remote_filename = zip_path
                            .file_name()
                            .expect("zip archive always has a file name")
                            .to_string_lossy()
                            .into_owned();
                        conn.set_path(zip_path);
                        conn.set_target(format!("/home/jellyfin/landing/{remote_filename}"));
                        let result: Result<(), Box<dyn std::error::Error + Send + Sync>> =
                            rt.block_on(send_data(conn, Some(&progress)));

                        match result {
                            Ok(_) => *status.lock().unwrap() = AppState::Sending,
                            Err(e) => {
                                *status.lock().unwrap() =
                                    AppState::Error(format!("Error during send: {e}"));
                                error!("{e}");
                                return;
                            }
                        };
                        info!("Sending archive done!");

                        info!("Writing metadata file");
                        if let Err(e) = create_meta_file(&meta_path, &metadata) {
                            *status.lock().unwrap() =
                                AppState::Error(format!("Error writing metadata: {e}"));
                            error!("{e}");
                            return;
                        }

                        info!("Sending metadata file");
                        let meta_remote_filename = meta_path
                            .file_name()
                            .expect("meta file always has a file name")
                            .to_string_lossy()
                            .into_owned();
                        let mut meta_conn = Connection::new(ADDRESS, "tech", PASSWORD, 22);
                        meta_conn.set_path(meta_path);
                        meta_conn
                            .set_target(format!("/home/jellyfin/landing/{meta_remote_filename}"));
                        let meta_result: Result<(), Box<dyn std::error::Error + Send + Sync>> =
                            // No progress for the few-byte .meta: a new bar would just flash
                            // by, the finished zip upload's bar stays up instead.
                            rt.block_on(send_data(meta_conn, None));

                        match meta_result {
                            Ok(_) => *status.lock().unwrap() = AppState::Done,
                            Err(e) => {
                                *status.lock().unwrap() =
                                    AppState::Error(format!("Error sending metadata: {e}"));
                                error!("{e}");
                                return;
                            }
                        };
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
    Ripping,
    Zipping,
    Sending,
    Done,
    Error(String),
}

impl Display for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AppState::Idle => write!(f, "Idle"),
            AppState::Ripping => write!(f, "Step 1/3: Ripping DvD"),
            AppState::Zipping => write!(f, "Step 2/3: Zipping up files"),
            AppState::Sending => write!(f, "Step 3/3: Sending data to remote"),
            AppState::Done => write!(f, "Done archiving data"),
            AppState::Error(msg) => write!(f, "Error Occured: {msg}"),
        }
    }
}
