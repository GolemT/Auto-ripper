use eframe::egui;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::JoinHandle;

use ripper_core::installer::setup;
use ripper_core::networking::start_connection_tailscale;

use crate::config::Config;
use crate::dashboard::Dashboard;
use crate::settings::SettingsForm;

pub enum Screen {
    Dashboard(Dashboard),
    Setup {
        handle: JoinHandle<anyhow::Result<()>>,
        config: Config,
    },
    Settings(SettingsForm),
}

impl Screen {
    pub fn start_setup(config: Config, demo: bool, tailscale_up: Arc<AtomicBool>) -> Screen {
        let handle = startup(&config, demo, tailscale_up);
        Screen::Setup { handle, config }
    }

    fn title(&self) -> &'static str {
        match self {
            Screen::Dashboard(_) => "Dashboard",
            Screen::Setup { .. } => "Setup",
            Screen::Settings(_) => "Settings",
        }
    }
}

pub struct App {
    pub screen: Screen,
    pub demo: bool,
    pub tailscale_up: Arc<AtomicBool>,
    pub output_path: PathBuf,
}

impl App {
    fn finish_setup(&mut self) {
        if !matches!(&self.screen, Screen::Setup { handle, .. } if handle.is_finished()) {
            return;
        }
        // Take the Setup screen out; the placeholder is overwritten right below.
        let old = std::mem::replace(&mut self.screen, Screen::Settings(SettingsForm::default()));
        let Screen::Setup { handle, config } = old else {
            unreachable!()
        };

        self.screen = match handle.join() {
            Ok(Ok(())) => Screen::Dashboard(Dashboard::new(config, self.output_path.clone())),
            Ok(Err(e)) => {
                Screen::Settings(SettingsForm::from_config(&config).with_error(format!("{e:#}")))
            }
            Err(_) => Screen::Settings(
                SettingsForm::from_config(&config).with_error("Setup crashed".into()),
            ),
        };
    }
}

impl eframe::App for App {
    /// State changes that don't draw anything; eframe calls this before every `ui`.
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.finish_setup();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // A cheap handle (Arc inside); cloned so it can be used while `ui` is borrowed mutably.
        let ctx = ui.ctx().clone();

        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading(self.screen.title());
            ui.separator();
            match &mut self.screen {
                Screen::Setup { .. } => {
                    ui.spinner();
                    ui.label("Installing dependencies and connecting...");
                    ctx.request_repaint();
                }
                Screen::Settings(form) => {
                    if let Some(config) = form.render(ui) {
                        self.screen =
                            Screen::start_setup(config, self.demo, self.tailscale_up.clone());
                    }
                }
                Screen::Dashboard(dashboard) => {
                    dashboard.render(ui, &ctx);
                }
            };
        });
    }
}

fn startup(
    config: &Config,
    demo: bool,
    tailscale_up: Arc<AtomicBool>,
) -> JoinHandle<anyhow::Result<()>> {
    let key = config.tailscale_auth_key.clone(); // the thread needs its own copy
    std::thread::spawn(move || {
        if demo {
            return Ok(());
        }
        setup()?;
        start_connection_tailscale(&key)?;
        tailscale_up.store(true, Ordering::SeqCst);
        Ok(())
    })
}
