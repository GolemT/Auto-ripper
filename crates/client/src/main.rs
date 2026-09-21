#![windows_subsystem = "windows"]

use eframe::egui;
use log::{error, info};
use shared::{ArchiveMetadata, ContentType, Movie, Show, create_meta_file};
use std::fmt::Display;
use std::fs::create_dir;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

mod installer;
mod logger;
mod mkv;
mod networking;
mod zip;

use networking::Connection;

use crate::logger::initialize_logging;

fn main() -> eframe::Result<()> {
    let home_dir = std::env::home_dir().expect("Couldnt find Home directory");
    let output_path = home_dir.join("Videos").join("staging");
    if !output_path.exists() {
        create_dir(&output_path).expect("Failed to create staging directory");
    }
    initialize_logging(&output_path).expect("Logging initialisation errored");
    installer::setup().expect("setup failed");
    networking::start_connection_tailscale().expect("tailscale connection failed");

    info!("Setup and networking completed");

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
                output_path: output_path,
                status: Arc::new(Mutex::new(AppState::Idle)),
                worker: None,
            }))
        }),
    );

    if let Err(e) = networking::stop_connection_tailscale() {
        error!("Failed to disconnect tailscale: {e}");
    }

    run_result
}

struct App {
    title: String,
    release_year: String,
    content_type: ContentType,
    season: String,
    disk: String,
    output_path: PathBuf,
    status: Arc<Mutex<AppState>>,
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
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            let busy = matches!(
                *self.status.lock().unwrap(),
                AppState::Ripping | AppState::Zipping | AppState::Sending
            );
            if busy {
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

                    let folder_name_for_ripping = folder_name.clone();
                    let status = self.status.clone();
                    let output = self.output_path.clone();
                    let ctx = ctx.clone();
                    let mut conn = Connection::new();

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
                        let rt = tokio::runtime::Runtime::new().unwrap();

                        info!("Starting Ripping");
                        let result =
                            rt.block_on(mkv::make_mkv(&output.join(folder_name_for_ripping)));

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
                        let result = rt.block_on(zip::zip_folder(folder_name_for_zip, output));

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
                            rt.block_on(async move { networking::send_data(conn).await });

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
                        let mut meta_conn = Connection::new();
                        meta_conn.set_path(meta_path);
                        meta_conn
                            .set_target(format!("/home/jellyfin/landing/{meta_remote_filename}"));
                        let meta_result: Result<(), Box<dyn std::error::Error + Send + Sync>> =
                            rt.block_on(async move { networking::send_data(meta_conn).await });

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
                ui.label(format!("Status: {}", self.status.lock().unwrap()));
            });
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
