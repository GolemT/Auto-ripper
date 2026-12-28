//! The client's look: a dark, terminal-style theme (Tokyo Night palette,
//! JetBrainsMono Nerd Font) and the few building blocks every screen shares
//! (cards, form fields, buttons, notices, the progress bar).
//!
//! Everything visual lives here, so restyling means editing this file only.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId,
    Margin, Response, RichText, Sense, Shadow, Stroke, TextEdit, TextStyle, Theme, Ui, vec2,
};
use std::sync::Arc;

/// Tokyo Night, the dark blue palette many Hyprland setups use.
pub mod palette {
    use eframe::egui::Color32;

    /// Top and bottom bar, the darkest layer.
    pub const CRUST: Color32 = Color32::from_rgb(0x13, 0x14, 0x1c);
    /// Window background.
    pub const BASE: Color32 = Color32::from_rgb(0x1a, 0x1b, 0x26);
    /// Cards.
    pub const SURFACE: Color32 = Color32::from_rgb(0x20, 0x23, 0x34);
    /// Recessed areas: text fields, progress track.
    pub const SUNKEN: Color32 = Color32::from_rgb(0x16, 0x17, 0x21);
    /// Secondary buttons.
    pub const RAISED: Color32 = Color32::from_rgb(0x2a, 0x2f, 0x45);
    pub const RAISED_HOVER: Color32 = Color32::from_rgb(0x34, 0x3a, 0x55);
    pub const BORDER: Color32 = Color32::from_rgb(0x2f, 0x34, 0x4d);
    pub const BORDER_HOVER: Color32 = Color32::from_rgb(0x46, 0x4d, 0x6e);
    /// Selected toggles and selected text.
    pub const SELECTION: Color32 = Color32::from_rgb(0x28, 0x34, 0x57);

    pub const TEXT: Color32 = Color32::from_rgb(0xc0, 0xca, 0xf5);
    pub const SUBTEXT: Color32 = Color32::from_rgb(0xa9, 0xb1, 0xd6);
    pub const MUTED: Color32 = Color32::from_rgb(0x73, 0x7a, 0xa2);

    pub const BLUE: Color32 = Color32::from_rgb(0x7a, 0xa2, 0xf7);
    pub const BLUE_BRIGHT: Color32 = Color32::from_rgb(0x9a, 0xb8, 0xff);
    pub const CYAN: Color32 = Color32::from_rgb(0x7d, 0xcf, 0xff);
    pub const MAGENTA: Color32 = Color32::from_rgb(0xbb, 0x9a, 0xf7);
    pub const GREEN: Color32 = Color32::from_rgb(0x9e, 0xce, 0x6a);
    pub const YELLOW: Color32 = Color32::from_rgb(0xe0, 0xaf, 0x68);
    pub const RED: Color32 = Color32::from_rgb(0xf7, 0x76, 0x8e);
}

/// Nerd Font glyphs, named after their `nf-*` names. Look up more on
/// nerdfonts.com/cheat-sheet; any of them is in the bundled font.
pub mod icon {
    pub const DISC: &str = "\u{f05ee}"; // nf-md-disc
    pub const ZIP: &str = "\u{f05c4}"; // nf-md-zip_box
    pub const UPLOAD: &str = "\u{f0167}"; // nf-md-cloud_upload
    pub const CHECK: &str = "\u{f05e0}"; // nf-md-check_circle
    pub const ERROR: &str = "\u{f0159}"; // nf-md-close_circle
    pub const ALERT: &str = "\u{f0026}"; // nf-md-alert
    pub const INFO: &str = "\u{f02fc}"; // nf-md-information
    pub const COG: &str = "\u{f0493}"; // nf-md-cog
    pub const BACK: &str = "\u{f004d}"; // nf-md-arrow_left
    pub const DOWNLOAD: &str = "\u{f01da}"; // nf-md-download
    pub const SERVER: &str = "\u{f048b}"; // nf-md-server
    pub const NETWORK: &str = "\u{f0318}"; // nf-md-lan_connect
    pub const PLAY: &str = "\u{f040a}"; // nf-md-play
    pub const SAVE: &str = "\u{f0193}"; // nf-md-content_save
    pub const MOVIE: &str = "\u{f0fce}"; // nf-md-movie_open
    pub const SHOW: &str = "\u{f07f4}"; // nf-md-television_classic
    pub const FOLDER: &str = "\u{f024b}"; // nf-md-folder
    pub const FOLDER_NETWORK: &str = "\u{f0870}"; // nf-md-folder_network
    pub const TITLE: &str = "\u{f05f4}"; // nf-md-format_title
    pub const CALENDAR: &str = "\u{f00ed}"; // nf-md-calendar
    pub const LAYERS: &str = "\u{f0328}"; // nf-md-layers
    pub const NUMBER: &str = "\u{f0423}"; // nf-md-pound
    pub const ACCOUNT: &str = "\u{f0004}"; // nf-md-account
    pub const LOCK: &str = "\u{f033e}"; // nf-md-lock
    pub const FINGERPRINT: &str = "\u{f0237}"; // nf-md-fingerprint
    pub const KEY: &str = "\u{f0306}"; // nf-md-key
    pub const IP: &str = "\u{f0a60}"; // nf-md-ip_network
    pub const ETHERNET: &str = "\u{f0200}"; // nf-md-ethernet
    pub const TIMER: &str = "\u{f051f}"; // nf-md-timer_sand
    pub const DOT: &str = "\u{f444}"; // nf-oct-dot_fill
    pub const PROMPT: &str = "\u{276f}"; // ❯
}

const FONT_REGULAR: &[u8] =
    include_bytes!("../assets/fonts/JetBrainsMonoNerdFont-Regular.subset.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../assets/fonts/JetBrainsMonoNerdFont-Bold.subset.ttf");

/// The bold font family; egui has no bold of its own, only a brighter color.
pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

/// Installs fonts, colors and spacing. Call once at startup.
pub fn apply(ctx: &egui::Context) {
    install_fonts(ctx);
    // The theme is dark only, whatever the OS asks for.
    ctx.set_theme(Theme::Dark);
    ctx.set_visuals_of(Theme::Dark, visuals());
    ctx.all_styles_mut(|style| {
        use FontFamily::{Monospace, Proportional};
        style.text_styles = [
            (TextStyle::Heading, FontId::new(19.0, bold())),
            (TextStyle::Body, FontId::new(14.0, Proportional)),
            (TextStyle::Button, FontId::new(14.0, Proportional)),
            (TextStyle::Monospace, FontId::new(13.5, Monospace)),
            (TextStyle::Small, FontId::new(12.0, Proportional)),
        ]
        .into();

        let spacing = &mut style.spacing;
        spacing.item_spacing = vec2(10.0, 10.0);
        spacing.button_padding = vec2(12.0, 7.0);
        spacing.interact_size.y = 34.0;
        spacing.window_margin = Margin::same(14);
        spacing.menu_margin = Margin::same(8);
        spacing.icon_spacing = 8.0;
        spacing.tooltip_width = 360.0;
    });
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "jetbrains".into(),
        Arc::new(FontData::from_static(FONT_REGULAR)),
    );
    fonts.font_data.insert(
        "jetbrains-bold".into(),
        Arc::new(FontData::from_static(FONT_BOLD)),
    );
    // In front of egui's defaults, which stay as fallback for anything
    // JetBrains Mono lacks (emoji, scripts it doesn't cover).
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, "jetbrains".into());
    }
    let mut bold_stack = vec!["jetbrains-bold".to_string()];
    bold_stack.extend(fonts.families[&FontFamily::Proportional].iter().cloned());
    fonts.families.insert(bold(), bold_stack);
    ctx.set_fonts(fonts);
}

fn visuals() -> egui::Visuals {
    use palette::*;
    let radius = CornerRadius::same(8);
    let mut v = egui::Visuals::dark();

    v.panel_fill = BASE;
    v.window_fill = SURFACE;
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_shadow = Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(90),
    };

    v.faint_bg_color = SURFACE;
    v.extreme_bg_color = SUNKEN;
    v.text_edit_bg_color = Some(SUNKEN);
    v.weak_text_color = Some(MUTED);
    v.hyperlink_color = BLUE;
    v.warn_fg_color = YELLOW;
    v.error_fg_color = RED;

    // Selected toggles and selected text, and the focus outline of text fields.
    v.selection.bg_fill = SELECTION;
    v.selection.stroke = Stroke::new(1.5, BLUE);
    v.text_cursor.stroke = Stroke::new(2.0, CYAN);

    let w = &mut v.widgets;
    // Labels, separators, card contents.
    w.noninteractive.bg_fill = SURFACE;
    w.noninteractive.weak_bg_fill = SURFACE;
    w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    w.noninteractive.corner_radius = radius;

    w.inactive.bg_fill = RAISED;
    w.inactive.weak_bg_fill = RAISED;
    w.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    w.inactive.corner_radius = radius;

    w.hovered.bg_fill = RAISED_HOVER;
    w.hovered.weak_bg_fill = RAISED_HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0, BORDER_HOVER);
    w.hovered.fg_stroke = Stroke::new(1.5, Color32::WHITE);
    w.hovered.corner_radius = radius;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = SELECTION;
    w.active.weak_bg_fill = SELECTION;
    w.active.bg_stroke = Stroke::new(1.0, BLUE);
    w.active.fg_stroke = Stroke::new(2.0, Color32::WHITE);
    w.active.corner_radius = radius;
    w.active.expansion = 0.0;

    w.open = w.active;
    v
}

/// Centers a column of at most `max_width`, so the layout doesn't stretch
/// into long, hard to read lines on a maximized window.
pub fn centered_column<R>(ui: &mut Ui, max_width: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let width = ui.available_width().min(max_width);
    let side = (ui.available_width() - width) / 2.0;
    ui.horizontal_top(|ui| {
        ui.add_space(side);
        ui.vertical(|ui| {
            ui.set_width(width);
            add(ui)
        })
        .inner
    })
    .inner
}

/// A rounded pane with an `icon title` header, like a terminal split.
pub fn card<R>(ui: &mut Ui, icon: &str, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_with(ui, icon, title, |_| {}, add)
}

/// [`card`] with something extra at the right end of its header, e.g. a toggle.
pub fn card_with<R>(
    ui: &mut Ui,
    icon: &str,
    title: &str,
    header_right: impl FnOnce(&mut Ui),
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    egui::Frame::new()
        .fill(palette::SURFACE)
        .stroke(Stroke::new(1.0, palette::BORDER))
        .corner_radius(12)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon).color(palette::BLUE).size(16.0));
                ui.label(
                    RichText::new(title)
                        .family(bold())
                        .color(palette::TEXT)
                        .size(15.0),
                );
                ui.with_layout(
                    egui::Layout::right_to_left(egui::Align::Center),
                    header_right,
                );
            });
            ui.add_space(2.0);
            add(ui)
        })
        .inner
}

/// A form field: a small `icon label` caption above its input.
pub fn field<R>(ui: &mut Ui, icon: &str, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(
            RichText::new(format!("{icon}  {label}"))
                .color(palette::SUBTEXT)
                .size(12.5),
        );
        add(ui)
    })
    .inner
}

/// Two fields side by side, the right one `right_width` wide.
pub fn field_row(
    ui: &mut Ui,
    right_width: f32,
    left: impl FnOnce(&mut Ui),
    right: impl FnOnce(&mut Ui),
) {
    ui.horizontal_top(|ui| {
        let left_width = ui.available_width() - right_width - ui.spacing().item_spacing.x;
        ui.vertical(|ui| {
            ui.set_width(left_width);
            left(ui);
        });
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            right(ui);
        });
    });
}

/// A single line text input that fills its column.
pub fn text_input(text: &mut String) -> TextEdit<'_> {
    TextEdit::singleline(text)
        .desired_width(f32::INFINITY)
        .margin(vec2(10.0, 8.0))
}

/// A small caption under a field, for format hints.
pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(palette::MUTED).size(11.5));
}

/// The main action of a screen: full width, accent colored, eases into a
/// lighter shade on hover.
pub fn primary_button(ui: &mut Ui, enabled: bool, icon: &str, text: &str) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
        let hover =
            ui.ctx()
                .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.12);
        let (fill, text_color) = if enabled {
            (
                palette::BLUE.lerp_to_gamma(palette::BLUE_BRIGHT, hover),
                palette::CRUST,
            )
        } else {
            (palette::RAISED, palette::MUTED)
        };
        let painter = ui.painter();
        painter.rect_filled(rect, 10, fill);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            format!("{icon}  {text}"),
            FontId::new(15.0, bold()),
            text_color,
        );
        if enabled {
            response.on_hover_cursor(CursorIcon::PointingHand)
        } else {
            response
        }
    })
    .inner
}

/// A frameless `icon text` button for bars.
pub fn bar_button(icon: &str, text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(format!("{icon}  {text}")).size(13.0))
        .fill(palette::RAISED)
        .corner_radius(8)
}

#[derive(Clone, Copy)]
pub enum Tone {
    Info,
    Success,
    Error,
}

impl Tone {
    fn color(self) -> Color32 {
        match self {
            Tone::Info => palette::BLUE,
            Tone::Success => palette::GREEN,
            Tone::Error => palette::RED,
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Tone::Info => icon::INFO,
            Tone::Success => icon::CHECK,
            Tone::Error => icon::ERROR,
        }
    }
}

/// A tinted, rounded message box, e.g. for a finished run or an error.
pub fn notice(ui: &mut Ui, tone: Tone, text: &str) {
    let color = tone.color();
    egui::Frame::new()
        .fill(color.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.5)))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.label(RichText::new(tone.icon()).color(color).size(15.0));
                ui.add(egui::Label::new(RichText::new(text).color(palette::TEXT)).wrap());
            });
        });
}

/// Validation problems, flowing side by side so a long list stays short,
/// and small, so they don't shout like errors.
pub fn issues(ui: &mut Ui, issues: &[String]) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(14.0, 4.0);
        for issue in issues {
            ui.label(
                RichText::new(format!("{}  {issue}", icon::ALERT))
                    .color(palette::YELLOW)
                    .size(12.5),
            );
        }
    });
}

/// Rounded progress bar. The fill eases towards `fraction` instead of
/// jumping with every update, and a soft highlight sweeps across it to show
/// it's alive during long stretches with little visible change.
///
/// `id` should change with the stage, so a new stage starts at its own
/// value instead of sliding back from the last one.
pub fn progress_bar(ui: &mut Ui, id: egui::Id, fraction: f32) {
    let fraction = ui
        .ctx()
        .animate_value_with_time(id, fraction.clamp(0.0, 1.0), 0.35);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 5, palette::SUNKEN);

    let mut filled = rect;
    filled.set_width(rect.width() * fraction);
    if filled.width() < 1.0 {
        return;
    }
    painter.rect_filled(filled, 5, palette::BLUE);

    let time = ui.input(|i| i.time) as f32;
    let sweep_width = 80.0;
    let x = filled.left() - sweep_width + (time * 0.5).fract() * (filled.width() + sweep_width);
    let sweep = egui::Rect::from_min_size(
        egui::pos2(x, filled.top()),
        vec2(sweep_width, filled.height()),
    );
    painter
        .with_clip_rect(filled)
        .rect_filled(sweep, 5, palette::CYAN.gamma_multiply(0.35));
}

/// A rounded pill, e.g. one step of the pipeline.
pub fn chip(ui: &mut Ui, text: &str, color: Color32, fill: Color32, stroke: Color32) {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(16)
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(color).size(13.0));
        });
}
