use eframe::egui;
use shared::ContentType;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
mod installer;
mod mkv;
mod networking;
mod zip;

use networking::Connection;

fn main() -> eframe::Result<()> {
    let _landing_folder = "/home/jellyfin/landing/";
    let _source_folder = "~/Videos/staging/";

    installer::setup().expect("setup failed");
    networking::start_connection_tailscale();
    networking::auth_connection_tailscale();

    eframe::run_native(
        "Movie Ripper",
        eframe::NativeOptions::default(),
        Box::new(|_cc| Ok(Box::new(App::default()))),
    )
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Rip,
    Upload,
}

#[derive(Default)]
struct App {
    mode: Option<Mode>, // None = start screen
    title: String,
    release_year: String,
    content_type: ContentType,
    disk: String,
    output_path: String,
    mkv_files: Vec<PathBuf>,
    running: Arc<AtomicBool>,
    status: Arc<Mutex<String>>,
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // collect dropped files (upload mode only)
        if self.mode == Some(Mode::Upload) {
            let dropped = ctx.input(|i| i.raw.dropped_files.clone());
            for f in dropped {
                if let Some(path) = f.path {
                    let is_mkv = path
                        .extension()
                        .map(|e| e.eq_ignore_ascii_case("mkv"))
                        .unwrap_or(false);
                    if is_mkv && !self.mkv_files.contains(&path) {
                        self.mkv_files.push(path);
                    }
                }
            }
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Movie Ripper");
            ui.separator();

            let Some(mode) = self.mode else {
                ui.label("What do you want to do?");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_sized([180.0, 50.0], egui::Button::new("Rip a disc"))
                        .clicked()
                    {
                        self.mode = Some(Mode::Rip);
                    }
                    if ui
                        .add_sized([180.0, 50.0], egui::Button::new("Upload own MKV files"))
                        .clicked()
                    {
                        self.mode = Some(Mode::Upload);
                    }
                });
                return;
            };

            let running = self.running.load(Ordering::SeqCst);

            if ui
                .add_enabled(!running, egui::Button::new("← Back"))
                .clicked()
            {
                self.mode = None;
                self.mkv_files.clear();
                return;
            }
            ui.add_space(4.0);

            self.naming_fields(ui);

            if mode == Mode::Upload {
                ui.separator();
                self.drop_zone(ctx, ui);
            }

            ui.separator();

            let folder_name = self.preview_folder_name();
            ui.label(format!("Folder name: {folder_name}"));

            let mut errors = self.validate();
            if mode == Mode::Upload && self.mkv_files.is_empty() {
                errors.push("No MKV files added".to_string());
            }
            for err in &errors {
                ui.colored_label(egui::Color32::RED, format!("⚠ {err}"));
            }

            ui.separator();

            let label = match mode {
                Mode::Rip => "Start Rip",
                Mode::Upload => "Start Upload",
            };
            let can_start = errors.is_empty() && !running;
            if ui.add_enabled(can_start, egui::Button::new(label)).clicked() {
                self.start_job(ctx, mode, folder_name);
            }

            ui.separator();
            ui.label(format!("Status: {}", self.status.lock().unwrap()));
        });
    }

    fn ui(&mut self, _ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        todo!()
    }
}

impl App {
    fn naming_fields(&mut self, ui: &mut egui::Ui) {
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
                    ui.selectable_value(&mut self.content_type, ContentType::Movie, "Movie");
                    ui.selectable_value(&mut self.content_type, ContentType::Show, "Show");
                });
                ui.end_row();

                if self.content_type == ContentType::Show {
                    ui.label("Disk:");
                    ui.text_edit_singleline(&mut self.disk);
                    ui.end_row();
                }
            });
    }

    fn drop_zone(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        let stroke_color = if hovering {
            egui::Color32::LIGHT_GREEN
        } else {
            ui.visuals().widgets.noninteractive.fg_stroke.color
        };

        egui::Frame::new()
            .stroke(egui::Stroke::new(2.0, stroke_color))
            .inner_margin(12.0)
            .corner_radius(6.0)
            .show(ui, |ui| {
                ui.set_min_size(egui::vec2(ui.available_width(), 100.0));
                ui.vertical_centered(|ui| {
                    ui.label("Drag & drop .mkv files here");
                });

                let mut remove = None;
                for (i, p) in self.mkv_files.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.small_button("✕").clicked() {
                            remove = Some(i);
                        }
                        ui.label(
                            p.file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default(),
                        );
                    });
                }
                if let Some(i) = remove {
                    self.mkv_files.remove(i);
                }
            });
    }

    fn start_job(&self, ctx: &egui::Context, mode: Mode, folder_name: String) {
        self.running.store(true, Ordering::SeqCst);

        let status = self.status.clone();
        let running_flag = self.running.clone();
        let ctx = ctx.clone();
        let output = self.output_path.clone();
        let files = self.mkv_files.clone();
        let mut conn = Connection::new();

        std::thread::spawn(move || {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let set = |msg: String| {
                *status.lock().unwrap() = msg;
                ctx.request_repaint();
            };
            let finish = || {
                running_flag.store(false, Ordering::SeqCst);
                ctx.request_repaint();
            };

            // Step 1: rip OR copy the user's files into the folder
            match mode {
                Mode::Rip => {
                    set("Ripping...".into());
                    if let Err(e) = rt.block_on(mkv::make_mkv(&folder_name, &output)) {
                        set(format!("Error: {e}"));
                        finish();
                        return;
                    }
                }
                Mode::Upload => {
                    set("Copying files...".into());
                    let dest = Path::new(&output).join(&folder_name);
                    let res = std::fs::create_dir_all(&dest).and_then(|_| {
                        for f in &files {
                            std::fs::copy(f, dest.join(f.file_name().unwrap()))?;
                        }
                        Ok(())
                    });
                    if let Err(e) = res {
                        set(format!("Error copying files: {e}"));
                        finish();
                        return;
                    }
                }
            }

            // Step 2: zip
            set("Zipping...".into());
            let zip_path = match rt.block_on(zip::zip_folder(folder_name.clone(), output.clone()))
            {
                Ok(p) => p,
                Err(e) => {
                    set(format!("Error zipping: {e}"));
                    finish();
                    return;
                }
            };

            // Step 3: send
            set("Sending data to the server...".into());
            conn.set_path(zip_path);
            conn.set_target(format!("/home/jellyfin/landing/{}", folder_name));
            let result: Result<(), Box<dyn std::error::Error + Send + Sync>> =
                rt.block_on(async move { networking::send_data(conn).await });

            set(match result {
                Ok(_) => "Done sending data".to_string(),
                Err(e) => format!("Error sending data: {e}"),
            });
            finish();
        });
    }

    // Builds the staging folder name, e.g. "s_sherlock_2010_Disk1" or "m_inception_2010"
    fn preview_folder_name(&self) -> String {
        let slug = self.title.trim().to_lowercase().replace(' ', "_");
        match self.content_type {
            ContentType::Movie => format!("m_{slug}_{}", self.release_year.trim()),
            ContentType::Show => format!(
                "s_{slug}_{}_Disk{}",
                self.release_year.trim(),
                self.disk.trim()
            ),
        }
    }

    // Returns a list of human-readable validation problems. Empty = ready to start.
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

        if self.content_type == ContentType::Show && self.disk.trim().is_empty() {
            errors.push("Disk is empty".to_string());
        }

        errors
    }
}