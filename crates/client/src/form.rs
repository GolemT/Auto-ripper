use eframe::egui::{self, RichText};
use shared::{ArchiveMetadata, ContentType, Movie, Show};

use crate::theme::{self, icon, palette};

#[derive(Default)]
pub struct Form {
    pub title: String,
    pub release_year: String,
    pub content_type: ContentType,
    pub season: String,
    pub disk: String,
}

impl Form {
    pub fn render(&mut self, ui: &mut egui::Ui) {
        theme::field(ui, icon::TITLE, "Title", |ui| {
            ui.add(theme::text_input(&mut self.title).hint_text("e.g. Inception"));
        });

        match self.content_type {
            ContentType::Movie => {
                theme::field(ui, icon::CALENDAR, "Release year", |ui| {
                    ui.add(theme::text_input(&mut self.release_year).hint_text("2010"));
                });
            }
            ContentType::Show => {
                ui.columns(3, |columns| {
                    theme::field(&mut columns[0], icon::CALENDAR, "Release year", |ui| {
                        ui.add(theme::text_input(&mut self.release_year).hint_text("2010"));
                    });
                    theme::field(&mut columns[1], icon::NUMBER, "Season", |ui| {
                        ui.add(theme::text_input(&mut self.season).hint_text("1"));
                    });
                    theme::field(&mut columns[2], icon::DISC, "Disk", |ui| {
                        ui.add(theme::text_input(&mut self.disk).hint_text("1"));
                    });
                });
            }
        }

        let folder_name = self.preview_folder_name();
        theme::field(ui, icon::FOLDER, "Folder name", |ui| {
            egui::Frame::new()
                .fill(palette::SUNKEN)
                .corner_radius(8)
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(folder_name)
                            .family(egui::FontFamily::Monospace)
                            .color(palette::CYAN),
                    );
                });
        });

        if let Err(errors) = self.parse() {
            theme::issues(ui, &errors);
        }
    }

    /// Builds the staging folder name, e.g. "s_sherlock_2010_Disk1" or "m_inception_2010"
    pub fn preview_folder_name(&self) -> String {
        let slug = slugify(&self.title);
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
    pub fn parse(&self) -> Result<ArchiveMetadata, Vec<String>> {
        let mut errors = Vec::new();

        let title = self.title.trim().to_string();
        if title.is_empty() {
            errors.push("Title is empty".to_string());
        };

        let release_year = parse_number(&self.release_year, "Release year", &mut errors);

        let meta = match self.content_type {
            ContentType::Movie => release_year.map(|release_year| {
                ArchiveMetadata::Movie(Movie {
                    title,
                    release_year,
                })
            }),
            ContentType::Show => {
                let season = parse_number(&self.season, "Season", &mut errors);
                let disk = parse_number(&self.disk, "Disk", &mut errors);
                match (release_year, season, disk) {
                    (Some(release_year), Some(season), Some(disk)) => {
                        Some(ArchiveMetadata::Show(Show {
                            title: self.title.trim().to_string(),
                            release_year,
                            season,
                            disk,
                        }))
                    }
                    _ => None,
                }
            }
        };

        match meta {
            Some(meta) if errors.is_empty() => Ok(meta),
            _ => Err(errors),
        }
    }
}

/// The movie/show toggle; it decides which fields the form shows, so it
/// sits in the card header. Meant for a right-to-left layout.
pub fn type_toggle(ui: &mut egui::Ui, content_type: &mut ContentType) {
    ui.selectable_value(
        content_type,
        ContentType::Show,
        RichText::new(format!("{}  Show", icon::SHOW)),
    );
    ui.selectable_value(
        content_type,
        ContentType::Movie,
        RichText::new(format!("{}  Movie", icon::MOVIE)),
    );
}

/// Turns a title into a folder-name-safe slug: lowercase letters and digits,
/// everything else collapsed into single `_`. Keeps `/`, `..`, `:` and the
/// like out of the staging folder name, which also gets deleted after a run.
fn slugify(title: &str) -> String {
    let mut slug = String::new();
    for c in title.trim().to_lowercase().chars() {
        if c.is_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('_') {
            slug.push('_');
        }
    }
    slug.trim_end_matches('_').to_string()
}

/// Helper function for parsing numbers
fn parse_number(value: &str, name: &str, errors: &mut Vec<String>) -> Option<i32> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugify_keeps_names_path_safe() {
        assert_eq!(slugify("Inception"), "inception");
        assert_eq!(slugify("  Hellsing Ultimate  "), "hellsing_ultimate");
        assert_eq!(
            slugify("AC/DC: Live at River Plate"),
            "ac_dc_live_at_river_plate"
        );
        assert_eq!(slugify("../../etc"), "etc");
        assert_eq!(slugify("Amélie"), "amélie");
    }

    #[test]
    fn parse_number_accepts_number() {
        let mut errors = Vec::new();
        assert_eq!(parse_number(" 3 ", "Disk", &mut errors), Some(3));
        assert!(errors.is_empty());
    }

    #[test]
    fn parse_number_rejects_text() {
        let mut errors = Vec::new();
        assert_eq!(parse_number("abc", "Disk", &mut errors), None);
        assert_eq!(errors, vec!["Disk must be a number"]);
    }
}
