use eframe::egui;
use shared::ContentType;
use std::sync::{Arc, Mutex};
mod installer;
mod mkv;
mod networking;
mod zip;

use networking::Connection;

fn main() -> eframe::Result<()> {
    let landing_folder = "/home/jellyfin/landing/";
    let source_folder = "~/Videos/staging/";

    installer::setup().expect("setup failed");
    networking::start_connection_tailscale();
    networking::auth_connection_tailscale();

    eframe::run_native(
        "Movie Ripper",
        eframe::NativeOptions::default(),
        Box::new(|_cc| Ok(Box::new(App::default()))),
    )
}

#[derive(Default)]
struct App {
    title: String,
    release_year: String,
    content_type: ContentType,
    disk: String,
    output_path: String,
    status: Arc<Mutex<String>>,
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Movie Ripper");
            ui.separator();
            let mut conn = Connection::new();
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

            ui.separator();

            let folder_name = self.preview_folder_name();
            let folder_name_for_send = folder_name.clone();

            ui.label(format!("Folder name: {folder_name}"));

            // collect validation problems
            let errors = self.validate();
            for err in &errors {
                ui.colored_label(egui::Color32::RED, format!("⚠ {err}"));
            }

            ui.separator();

            let can_start = errors.is_empty();
            if ui
                .add_enabled(can_start, egui::Button::new("Start Rip"))
                .clicked()
            {
                *self.status.lock().unwrap() = "Ripping...".to_string();

                let folder_name_for_ripping = folder_name.clone();
                let output = self.output_path.clone();

                let status_for_rip = self.status.clone();
                let ctx_for_rip = ctx.clone();

                let ripping = std::thread::spawn(move || {
                    let rt = tokio::runtime::Runtime::new().unwrap();
                    let result = rt.block_on(mkv::make_mkv(&folder_name_for_ripping, &output));

                    let mut s = status_for_rip.lock().unwrap();
                    *s = match result {
                        Ok(_) => "Done".to_string(),
                        Err(e) => format!("Error: {e}"),
                    };
                    ctx_for_rip.request_repaint();
                });

                ripping.join().unwrap();
                *self.status.lock().unwrap() = "Zipping...".to_string();

                let status_for_zip = self.status.clone();
                let ctx_for_zip = ctx.clone();
                let output_for_zip = self.output_path.clone();
                let folder_name_for_zip = folder_name.clone();

                let zipping = std::thread::spawn(move || {
                    let rt = tokio::runtime::Runtime::new().unwrap();
                    let result = rt.block_on(zip::zip_folder(folder_name_for_zip, output_for_zip));

                    let mut s = status_for_zip.lock().unwrap();
                    let zip_path = match result {
                        Ok(path) => {
                            *s = "Zipped".to_string();
                            Some(path)
                        }
                        Err(e) => {
                            *s = format!("Error zipping: {e}");
                            None
                        }
                    };
                    ctx_for_zip.request_repaint();
                    zip_path
                });

                let zip_path = match zipping.join().unwrap() {
                    Some(path) => path,
                    None => return, // zipping failed — bail before sending, status already set
                };

                *self.status.lock().unwrap() = "Sending data to the server...".to_string();

                let status_for_send = self.status.clone();
                let ctx_for_send = ctx.clone();

                conn.set_path(zip_path.clone());
                conn.set_target(format!("/home/jellyfin/landing/{}", &folder_name_for_send));
                let sending = std::thread::spawn(move || {
                    let rt = tokio::runtime::Runtime::new().unwrap();
                    let result: Result<(), Box<dyn std::error::Error + Send + Sync>> =
                        rt.block_on(async move { networking::send_data(conn).await });

                    let mut s = status_for_send.lock().unwrap();
                    *s = match result {
                        Ok(_) => "Done sending data".to_string(),
                        Err(e) => format!("Error sending data: {e}"),
                    };
                    ctx_for_send.request_repaint();
                });
                //sending.join().unwrap();
            }
            ui.separator();
            ui.label(format!("Status: {}", self.status.lock().unwrap()));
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
                "s_{slug}_{}_Disk{}",
                self.release_year.trim(),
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

        if self.content_type == ContentType::Show && self.disk.trim().is_empty() {
            errors.push("Disk is empty".to_string());
        }

        errors
    }
}
