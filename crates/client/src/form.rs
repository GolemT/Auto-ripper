use eframe::egui;
use shared::{ArchiveMetadata, ContentType, Movie, Show};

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
        match self.parse() {
            Ok(_) => (),
            Err(errors) => {
                for err in &errors {
                    ui.colored_label(egui::Color32::RED, format!("⚠ {err}"));
                }
            }
        };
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
