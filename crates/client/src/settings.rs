use crate::config::Config;
use eframe::egui;
use ripper_core::networking::HostKey;

#[derive(Default)]
pub struct SettingsForm {
    server_address: String,
    server_port: String,
    server_user: String,
    server_password: String,
    server_host_key: String,
    remote_dir: String,
    tailscale_auth_key: String,
    error: Option<String>,
}

impl SettingsForm {
    pub fn from_config(c: &Config) -> Self {
        Self {
            server_address: c.server_address.clone(),
            server_port: c.server_port.to_string(),
            server_user: c.server_user.clone(),
            server_password: c.server_password.clone(),
            server_host_key: c.server_host_key.clone().unwrap_or_default(),
            remote_dir: c.remote_dir.clone(),
            tailscale_auth_key: c.tailscale_auth_key.clone(),
            error: None,
        }
    }

    pub fn parse(&self) -> Result<Config, Vec<String>> {
        let mut errors = vec![];

        let address = self.server_address.trim().to_string();
        if address.is_empty() {
            errors.push("Address is empty".to_string());
        };

        let user = self.server_user.trim().to_string();
        if user.is_empty() {
            errors.push("User is empty".to_string());
        };

        let password = self.server_password.trim().to_string();
        if password.is_empty() {
            errors.push("Password is empty".to_string());
        };

        let host_key = self.server_host_key.trim().to_string();
        if host_key.is_empty() {
            errors.push("Server fingerprint is empty".to_string());
        } else if host_key.parse::<HostKey>().is_err() {
            errors.push("Server fingerprint must look like SHA256:AbC123…".to_string());
        };

        let remote_dir = self.remote_dir.trim().to_string();
        if remote_dir.is_empty() {
            errors.push("Remote dir is empty".to_string());
        };

        let tailscale_auth_key = self.tailscale_auth_key.trim().to_string();
        if tailscale_auth_key.is_empty() {
            errors.push("Tailscale Auth key is empty".to_string());
        };

        let port = parse_number(&self.server_port, "Port", &mut errors);

        let config = port.map(|port| Config {
            server_address: address,
            server_port: port,
            server_user: user,
            server_password: password,
            server_host_key: Some(host_key),
            remote_dir,
            tailscale_auth_key,
        });
        match config {
            Some(config) if errors.is_empty() => Ok(config),
            _ => Err(errors),
        }
    }

    pub fn with_error(mut self, error: String) -> Self {
        self.error = Some(error);
        self
    }

    pub fn render(&mut self, ui: &mut egui::Ui) -> Option<Config> {
        egui::Grid::new("settings_grid")
            .num_columns(2)
            .spacing([10.0, 8.0])
            .show(ui, |ui| {
                ui.label("Server Address:");
                ui.text_edit_singleline(&mut self.server_address);
                ui.end_row();

                ui.label("Server Port:");
                ui.text_edit_singleline(&mut self.server_port);
                ui.end_row();

                ui.label("Server User:");
                ui.text_edit_singleline(&mut self.server_user);
                ui.end_row();

                ui.label("Server Password:");
                ui.add(egui::TextEdit::singleline(&mut self.server_password).password(true));
                ui.end_row();

                ui.label("Server Fingerprint:");
                ui.add(egui::TextEdit::singleline(&mut self.server_host_key).hint_text("SHA256:…"))
                    .on_hover_text(
                        "The server's SSH host key fingerprint. On a machine that has \
                     connected before: ssh-keygen -lF <server address> (use the \
                     ED25519 line). On the server itself: \
                     ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub",
                    );
                ui.end_row();

                ui.label("Remote Directory:");
                ui.text_edit_singleline(&mut self.remote_dir);
                ui.end_row();

                ui.label("Tailscale Authkey:");
                ui.add(egui::TextEdit::singleline(&mut self.tailscale_auth_key).password(true));
                ui.end_row();
            });

        ui.separator();

        let parsed = self.parse();
        if let Err(errors) = &parsed {
            for err in errors {
                ui.colored_label(egui::Color32::RED, format!("⚠ {err}"));
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::RED, error); // previously never displayed
        }

        let clicked = ui
            .add_enabled(parsed.is_ok(), egui::Button::new("Save & connect"))
            .clicked();
        if !clicked {
            return None;
        }

        let config = parsed.ok()?; // `?` on Option: None → render returns None
        match config.save() {
            Ok(()) => Some(config),
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                None
            }
        }
    }
}

/// Helper function for parsing numbers
fn parse_number(value: &str, name: &str, errors: &mut Vec<String>) -> Option<u16> {
    let value = value.trim();
    if value.is_empty() {
        errors.push(format!("{name} is empty"));
        return None;
    }
    match value.parse() {
        Ok(n) => Some(n),
        Err(_) => {
            errors.push(format!("{name} must be a number"));
            None
        }
    }
}
