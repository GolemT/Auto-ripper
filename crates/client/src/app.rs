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
use crate::theme::{self, Tone, icon, palette};
use crate::update::UpdateState;

/// The client's version, taken from its Cargo.toml at compile time.
const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));

pub enum Screen {
    Dashboard(Dashboard),
    Setup {
        handle: JoinHandle<anyhow::Result<()>>,
        config: Config,
    },
    Settings {
        form: SettingsForm,
        /// The dashboard the settings were opened from, restored untouched
        /// by "Back". `None` when there is nothing to go back to (first
        /// launch, broken config, failed setup).
        back_to: Option<Box<Dashboard>>,
    },
}

/// Screen changes requested by the top bar, applied once drawing is done.
enum Navigation {
    OpenSettings,
    Back,
}

impl Screen {
    /// Settings without a way back, e.g. on first launch.
    pub fn settings(form: SettingsForm) -> Screen {
        Screen::Settings {
            form,
            back_to: None,
        }
    }

    pub fn start_setup(config: Config, demo: bool, tailscale_up: Arc<AtomicBool>) -> Screen {
        let handle = startup(&config, demo, tailscale_up);
        Screen::Setup { handle, config }
    }

    fn title(&self) -> &'static str {
        match self {
            Screen::Dashboard(_) => "dashboard",
            Screen::Setup { .. } => "setup",
            Screen::Settings { .. } => "settings",
        }
    }
}

pub struct App {
    pub screen: Screen,
    pub demo: bool,
    pub tailscale_up: Arc<AtomicBool>,
    pub output_path: PathBuf,
    pub update: UpdateState,
}

impl App {
    fn finish_setup(&mut self) {
        if !matches!(&self.screen, Screen::Setup { handle, .. } if handle.is_finished()) {
            return;
        }
        // Take the Setup screen out; the placeholder is overwritten right below.
        let old = std::mem::replace(&mut self.screen, Screen::settings(SettingsForm::default()));
        let Screen::Setup { handle, config } = old else {
            unreachable!()
        };

        self.screen = match handle.join() {
            Ok(Ok(())) => Screen::Dashboard(Dashboard::new(config, self.output_path.clone())),
            Ok(Err(e)) => {
                Screen::settings(SettingsForm::from_config(&config).with_error(format!("{e:#}")))
            }
            Err(_) => Screen::settings(
                SettingsForm::from_config(&config).with_error("Setup crashed".into()),
            ),
        };
    }

    fn navigate(&mut self, navigation: Navigation) {
        // Take the current screen out to move its contents; the placeholder
        // is always overwritten below.
        let old = std::mem::replace(&mut self.screen, Screen::settings(SettingsForm::default()));
        self.screen = match (navigation, old) {
            (Navigation::OpenSettings, Screen::Dashboard(dashboard)) => Screen::Settings {
                form: SettingsForm::from_config(&dashboard.config),
                back_to: Some(Box::new(dashboard)),
            },
            (
                Navigation::Back,
                Screen::Settings {
                    back_to: Some(dashboard),
                    ..
                },
            ) => Screen::Dashboard(*dashboard),
            // The buttons only exist where these make sense; anything else
            // just keeps the screen as it was.
            (_, unchanged) => unchanged,
        };
    }

    /// True while a rip runs; replacing the executable then has to wait.
    fn is_busy(&self) -> bool {
        matches!(&self.screen, Screen::Dashboard(dashboard) if dashboard.is_busy())
    }

    /// Left of the version: an "Update" button when a newer release exists,
    /// otherwise the state of a running or finished update.
    fn update_widget(&mut self, ui: &mut egui::Ui) {
        let busy = self.is_busy();
        match &self.update {
            UpdateState::Checking(_) | UpdateState::Idle => {}
            UpdateState::Available(release) => {
                let label = format!("Update to v{}", release.version());
                let response = ui
                    .add_enabled(!busy, theme::bar_button(icon::DOWNLOAD, &label))
                    .on_hover_text(format!("v{} is available", release.version()))
                    .on_disabled_hover_text("Not available while a rip is running");
                if response.clicked() {
                    self.update.start_install();
                }
            }
            UpdateState::Installing { release, .. } => {
                ui.weak(format!("Updating to v{}…", release.version()));
                ui.add(egui::Spinner::new().size(14.0).color(palette::BLUE));
            }
            UpdateState::Installed => {
                ui.colored_label(
                    palette::GREEN,
                    format!("{}  Updated, restart to finish", icon::CHECK),
                );
            }
            UpdateState::Failed { error, .. } => {
                let retry = ui
                    .add_enabled(!busy, theme::bar_button(icon::DOWNLOAD, "Retry update"))
                    .on_disabled_hover_text("Not available while a rip is running");
                ui.colored_label(palette::RED, format!("{}  Update failed", icon::ERROR))
                    .on_hover_text(error.as_str());
                if retry.clicked() {
                    self.update.start_install();
                }
            }
        }
    }

    /// Left end of the status bar: whether the tunnel to the server is up.
    fn connection_status(&self, ui: &mut egui::Ui) {
        let (color, text) = if self.demo {
            (palette::MAGENTA, "demo mode")
        } else if matches!(self.screen, Screen::Setup { .. }) {
            (palette::YELLOW, "connecting…")
        } else if self.tailscale_up.load(Ordering::SeqCst) {
            (palette::GREEN, "tailscale connected")
        } else {
            (palette::MUTED, "offline")
        };
        ui.label(egui::RichText::new(icon::DOT).color(color).size(10.0));
        ui.label(
            egui::RichText::new(format!("{}  {text}", icon::NETWORK))
                .color(palette::SUBTEXT)
                .size(12.5),
        );
    }

    /// Top-right button of the current screen, if it has one.
    fn top_bar_button(&self, ui: &mut egui::Ui) -> Option<Navigation> {
        match &self.screen {
            Screen::Dashboard(dashboard) => {
                // Leaving mid-rip would drop the run's status display.
                let response = ui
                    .add_enabled(
                        !dashboard.is_busy(),
                        theme::bar_button(icon::COG, "Settings"),
                    )
                    .on_disabled_hover_text("Not available while a rip is running");
                response.clicked().then_some(Navigation::OpenSettings)
            }
            Screen::Settings {
                back_to: Some(_), ..
            } => ui
                .add(theme::bar_button(icon::BACK, "Back"))
                .on_hover_text("Discard changes and return")
                .clicked()
                .then_some(Navigation::Back),
            _ => None,
        }
    }
}

impl eframe::App for App {
    /// State changes that don't draw anything; eframe calls this before every `ui`.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.finish_setup();
        self.update.poll();
        // egui only redraws on input; keep polling until the thread is done.
        if self.update.is_running() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // A cheap handle (Arc inside); cloned so it can be used while `ui` is borrowed mutably.
        let ctx = ui.ctx().clone();
        let bar_frame = egui::Frame::new()
            .fill(palette::CRUST)
            .inner_margin(egui::Margin::symmetric(16, 8));

        let mut navigation = None;
        egui::Panel::top("top_bar")
            .frame(bar_frame)
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Reads like a shell prompt: `<disc> auto-ripper ❯ dashboard`
                    ui.label(
                        egui::RichText::new(icon::DISC)
                            .color(palette::BLUE)
                            .size(18.0),
                    );
                    ui.label(
                        egui::RichText::new("auto-ripper")
                            .family(theme::bold())
                            .color(palette::BLUE)
                            .size(15.0),
                    );
                    ui.label(egui::RichText::new(icon::PROMPT).color(palette::MUTED));
                    ui.label(
                        egui::RichText::new(self.screen.title())
                            .color(palette::MAGENTA)
                            .size(15.0),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        navigation = self.top_bar_button(ui);
                    });
                });
            });
        if let Some(navigation) = navigation {
            self.navigate(navigation);
        }

        egui::Panel::bottom("status_bar")
            .frame(bar_frame.inner_margin(egui::Margin::symmetric(16, 4)))
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    self.connection_status(ui);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(VERSION)
                                .color(palette::MUTED)
                                .size(12.5),
                        );
                        self.update_widget(ui);
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(palette::BASE))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        ui.add_space(18.0);
                        theme::centered_column(ui, 680.0, |ui| {
                            ui.spacing_mut().item_spacing.y = 14.0;
                            match &mut self.screen {
                                Screen::Setup { .. } => {
                                    setup_screen(ui);
                                    ctx.request_repaint();
                                }
                                Screen::Settings { form, .. } => {
                                    if let Some(config) = form.render(ui) {
                                        self.screen = Screen::start_setup(
                                            config,
                                            self.demo,
                                            self.tailscale_up.clone(),
                                        );
                                    }
                                }
                                Screen::Dashboard(dashboard) => {
                                    dashboard.render(ui, &ctx);
                                }
                            };
                        });
                        ui.add_space(18.0);
                    });
            });
    }
}

fn setup_screen(ui: &mut egui::Ui) {
    theme::card(ui, icon::TIMER, "Getting ready", |ui| {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(18.0).color(palette::BLUE));
            ui.label("Installing dependencies and connecting to the server…");
        });
        theme::notice(
            ui,
            Tone::Info,
            "On first launch this installs Tailscale and MakeMKV, which can take a minute.",
        );
    });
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
