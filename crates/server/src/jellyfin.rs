use std::{
    fs::{create_dir_all, read_dir, remove_dir, remove_dir_all, rename},
    io,
    path::{Path, PathBuf},
};

use anyhow::{anyhow, bail};
use log::{debug, error, info, warn};
use shared::{Movie, Show};

const MOVIES_ROOT: &str = "/home/jellyfin/movies";
const SHOWS_ROOT: &str = "/home/jellyfin/shows";

/// The Jellyfin library folders. Titles passed in here must already be
/// sanitized (`sanitize::sanitize_metadata`).
///
/// Moves into the library are plain renames, so the library has to be on the
/// same filesystem as `delivery`.
pub struct Library {
    movies: PathBuf,
    shows: PathBuf,
}

impl Default for Library {
    fn default() -> Self {
        Self::new(MOVIES_ROOT, SHOWS_ROOT)
    }
}

impl Library {
    pub fn new(movies: impl Into<PathBuf>, shows: impl Into<PathBuf>) -> Self {
        Self {
            movies: movies.into(),
            shows: shows.into(),
        }
    }

    /// The folder of a copy of this movie already in the library, if any.
    /// Matched ignoring case: Jellyfin treats `inception (2010)` and
    /// `Inception (2010)` as the same movie.
    pub fn existing_movie(&self, movie: &Movie) -> io::Result<Option<PathBuf>> {
        find_ignoring_case(&self.movies, &movie_dir_name(movie))
    }

    /// Fails if any of `files` (by file name) is already in the season
    /// folder, so a disc that was delivered before isn't transcoded again
    /// only to fail at the very end.
    pub fn check_show_collisions(&self, show: &Show, files: &[PathBuf]) -> anyhow::Result<()> {
        let season_dir = self.season_dir(show)?;
        let existing: Vec<String> = files
            .iter()
            .filter_map(|f| f.file_name())
            .filter(|name| season_dir.join(name).exists())
            .map(|name| name.to_string_lossy().into_owned())
            .collect();
        if !existing.is_empty() {
            bail!(
                "Already in {}: {}",
                season_dir.display(),
                existing.join(", ")
            );
        }
        Ok(())
    }

    /// Moves the transcoded files in `source_dir` into the library: the
    /// largest becomes `Title (Year)/Title (Year).<ext>`, the rest go to
    /// `extras/`.
    ///
    /// With `replace`, that existing movie folder is swapped out for the new
    /// one. It's first moved next to `source_dir`, out of the library, and
    /// only deleted once the new copy is fully in place; if delivering fails,
    /// it's moved back, so the library never ends up with neither copy.
    pub fn deliver_movie(
        &self,
        movie: &Movie,
        source_dir: &Path,
        replace: Option<&Path>,
    ) -> anyhow::Result<()> {
        let Some(old_dir) = replace else {
            return self.move_movie_files(movie, source_dir);
        };

        let backup = backup_path(source_dir)?;
        if backup.exists() {
            remove_dir_all(&backup)?;
        }
        info!(
            "Replacing {}: moving it aside to {}",
            old_dir.display(),
            backup.display()
        );
        rename(old_dir, &backup)?;

        match self.move_movie_files(movie, source_dir) {
            Ok(()) => {
                if let Err(err) = remove_dir_all(&backup) {
                    warn!("Failed to remove replaced {}: {err}", backup.display());
                }
                Ok(())
            }
            Err(err) => {
                warn!("Restoring {} after failed delivery", old_dir.display());
                if let Err(restore_err) = rename(&backup, old_dir) {
                    error!(
                        "Failed to restore {} from {}: {restore_err}",
                        old_dir.display(),
                        backup.display()
                    );
                }
                Err(err)
            }
        }
    }

    fn move_movie_files(&self, movie: &Movie, source_dir: &Path) -> anyhow::Result<()> {
        let dir_name = movie_dir_name(movie);
        let target_dir = self.movies.join(&dir_name);
        let extras_dir = target_dir.join("extras");
        info!("Moving movie \"{dir_name}\" into {}", target_dir.display());

        let files = files_in(source_dir)?;
        let main_file = largest(&files)?
            .ok_or_else(|| anyhow!("No files found in {}", source_dir.display()))?;

        create_dir_all(&target_dir)?;
        let mut moves = Moves::default();
        for source_file in &files {
            let target_file = if *source_file == main_file {
                let extension = source_file
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .ok_or_else(|| anyhow!("Source file has no extension"))?;
                target_dir.join(format!("{dir_name}.{extension}"))
            } else {
                create_dir_all(&extras_dir)?;
                let file_name = source_file
                    .file_name()
                    .ok_or_else(|| anyhow!("Source file has no file name"))?;
                extras_dir.join(file_name)
            };
            if let Err(err) = moves.move_file(source_file, &target_file) {
                moves.rollback();
                // Only removes them if empty, i.e. if this run created them.
                let _ = remove_dir(&extras_dir);
                let _ = remove_dir(&target_dir);
                return Err(err);
            }
        }
        info!("Movie \"{dir_name}\" delivered");
        Ok(())
    }

    /// Moves every file in `source_dir` into `Show/Season NN/`, keeping its
    /// name. Never overwrites an episode that's already there.
    pub fn deliver_show(&self, show: &Show, source_dir: &Path) -> anyhow::Result<()> {
        let target_dir = self.season_dir(show)?;
        info!(
            "Moving show \"{}\" season {} into {}",
            show.title,
            show.season,
            target_dir.display()
        );
        create_dir_all(&target_dir)?;

        let mut moves = Moves::default();
        for source_file in files_in(source_dir)? {
            let file_name = source_file
                .file_name()
                .ok_or_else(|| anyhow!("Source path has no file name"))?;
            if let Err(err) = moves.move_file(&source_file, &target_dir.join(file_name)) {
                moves.rollback();
                return Err(err);
            }
        }
        info!("Show \"{}\" season {} delivered", show.title, show.season);
        Ok(())
    }

    /// `Show/Season NN`, reusing the show's folder if it already exists
    /// with different capitalization, so one show doesn't end up split
    /// across two folders.
    fn season_dir(&self, show: &Show) -> io::Result<PathBuf> {
        let show_dir = find_ignoring_case(&self.shows, &show.title)?
            .unwrap_or_else(|| self.shows.join(&show.title));
        Ok(show_dir.join(format!("Season {:02}", show.season)))
    }
}

/// `Title (Year)`, Jellyfin's naming for movie folders and files.
fn movie_dir_name(movie: &Movie) -> String {
    format!("{} ({})", movie.title, movie.release_year)
}

/// The main file of a movie folder: its largest file, extras excluded.
pub fn main_file(movie_dir: &Path) -> anyhow::Result<Option<PathBuf>> {
    Ok(largest(&files_in(movie_dir)?)?)
}

/// Where a replaced movie waits until its replacement is in place: next to
/// the delivery folder, e.g. `delivery/m_inception_2010.replaced`. If the
/// daemon dies in between, the startup sweep of `delivery` removes it.
fn backup_path(source_dir: &Path) -> anyhow::Result<PathBuf> {
    let name = source_dir
        .file_name()
        .ok_or_else(|| anyhow!("{} has no folder name", source_dir.display()))?;
    Ok(source_dir.with_file_name(format!("{}.replaced", name.to_string_lossy())))
}

/// The entry of `dir` named `name`, compared ignoring case. `None` if there
/// is none, or `dir` doesn't exist yet.
fn find_ignoring_case(dir: &Path, name: &str) -> io::Result<Option<PathBuf>> {
    let entries = match read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    let wanted = name.to_lowercase();
    for entry in entries {
        let entry = entry?;
        if entry.file_name().to_string_lossy().to_lowercase() == wanted {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

/// The files (not folders) directly inside `dir`.
pub fn files_in(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in read_dir(dir)? {
        let path = entry?.path();
        if path.is_file() {
            files.push(path);
        }
    }
    Ok(files)
}

pub fn largest(files: &[PathBuf]) -> io::Result<Option<PathBuf>> {
    let mut best: Option<(u64, &PathBuf)> = None;
    for file in files {
        let size = file.metadata()?.len();
        if best.is_none_or(|(best_size, _)| size > best_size) {
            best = Some((size, file));
        }
    }
    Ok(best.map(|(_, file)| file.clone()))
}

/// The renames done so far, so a failed delivery can be undone and never
/// leaves half a movie or season in the library.
#[derive(Default)]
struct Moves(Vec<(PathBuf, PathBuf)>);

impl Moves {
    /// Moves `source` to `target`, refusing to replace anything already at
    /// `target`; `rename` itself would overwrite it silently.
    fn move_file(&mut self, source: &Path, target: &Path) -> anyhow::Result<()> {
        if target.exists() {
            bail!("{} already exists in the library", target.display());
        }
        debug!("Renaming {} -> {}", source.display(), target.display());
        rename(source, target).map_err(|err| {
            anyhow!(
                "Failed to move {} into Jellyfin library: {err}",
                source.display()
            )
        })?;
        self.0.push((source.to_path_buf(), target.to_path_buf()));
        Ok(())
    }

    /// Best effort: reverses the renames, newest first. A failure here is
    /// logged, not returned; the caller is already handling the original
    /// error.
    fn rollback(&self) {
        for (source, target) in self.0.iter().rev() {
            warn!(
                "Rolling back move: {} -> {}",
                target.display(),
                source.display()
            );
            if let Err(err) = rename(target, source) {
                error!(
                    "Failed to roll back {} -> {}: {err}",
                    target.display(),
                    source.display()
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    struct Setup {
        _tmp: TempDir,
        library: Library,
        movies: PathBuf,
        shows: PathBuf,
        delivery: PathBuf,
    }

    fn setup() -> Setup {
        let tmp = tempfile::tempdir().unwrap();
        let movies = tmp.path().join("movies");
        let shows = tmp.path().join("shows");
        let delivery = tmp.path().join("delivery").join("job");
        fs::create_dir_all(&delivery).unwrap();
        Setup {
            library: Library::new(&movies, &shows),
            movies,
            shows,
            delivery,
            _tmp: tmp,
        }
    }

    fn inception() -> Movie {
        Movie {
            title: "Inception".into(),
            release_year: 2010,
        }
    }

    fn sherlock() -> Show {
        Show {
            title: "Sherlock".into(),
            release_year: 2010,
            season: 1,
            disk: 1,
        }
    }

    fn write(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    #[test]
    fn finds_existing_movie_ignoring_case() {
        let s = setup();
        assert_eq!(s.library.existing_movie(&inception()).unwrap(), None);

        let existing = s.movies.join("inception (2010)");
        fs::create_dir_all(&existing).unwrap();
        assert_eq!(
            s.library.existing_movie(&inception()).unwrap(),
            Some(existing)
        );
    }

    #[test]
    fn delivers_main_file_and_extras() {
        let s = setup();
        write(&s.delivery.join("t00.mkv"), "the movie, longest");
        write(&s.delivery.join("t01.mkv"), "extra");

        s.library
            .deliver_movie(&inception(), &s.delivery, None)
            .unwrap();

        let dir = s.movies.join("Inception (2010)");
        assert!(dir.join("Inception (2010).mkv").exists());
        assert!(dir.join("extras").join("t01.mkv").exists());
    }

    #[test]
    fn replacing_swaps_out_the_old_folder() {
        let s = setup();
        let old = s.movies.join("inception (2010)");
        write(&old.join("inception (2010).mkv"), "old");
        write(&old.join("extras").join("old_extra.mkv"), "old extra");
        write(&s.delivery.join("t00.mkv"), "new");

        s.library
            .deliver_movie(&inception(), &s.delivery, Some(&old))
            .unwrap();

        assert!(!old.exists());
        let new = s
            .movies
            .join("Inception (2010)")
            .join("Inception (2010).mkv");
        assert_eq!(fs::read_to_string(new).unwrap(), "new");
        assert!(!backup_path(&s.delivery).unwrap().exists());
    }

    #[test]
    fn failed_replacement_restores_the_old_folder() {
        let s = setup();
        let old = s.movies.join("Inception (2010)");
        write(&old.join("Inception (2010).mkv"), "old");
        // No files to deliver: fails after the old folder was moved aside.
        let result = s
            .library
            .deliver_movie(&inception(), &s.delivery, Some(&old));

        assert!(result.is_err());
        assert_eq!(
            fs::read_to_string(old.join("Inception (2010).mkv")).unwrap(),
            "old"
        );
        assert!(!backup_path(&s.delivery).unwrap().exists());
    }

    #[test]
    fn show_collision_is_found_before_transcoding() {
        let s = setup();
        let staged = vec![PathBuf::from("/staging/job/title_t00.mkv")];
        s.library
            .check_show_collisions(&sherlock(), &staged)
            .unwrap();

        write(
            &s.shows
                .join("Sherlock")
                .join("Season 01")
                .join("title_t00.mkv"),
            "already delivered",
        );
        let err = s
            .library
            .check_show_collisions(&sherlock(), &staged)
            .unwrap_err();
        assert!(err.to_string().contains("title_t00.mkv"));
    }

    #[test]
    fn show_delivery_never_overwrites_and_rolls_back() {
        let s = setup();
        let season = s.shows.join("Sherlock").join("Season 01");
        write(&season.join("b.mkv"), "already delivered");
        write(&s.delivery.join("a.mkv"), "new a");
        write(&s.delivery.join("b.mkv"), "new b");

        assert!(s.library.deliver_show(&sherlock(), &s.delivery).is_err());

        assert_eq!(
            fs::read_to_string(season.join("b.mkv")).unwrap(),
            "already delivered"
        );
        assert!(!season.join("a.mkv").exists());
        assert!(s.delivery.join("a.mkv").exists());
    }

    #[test]
    fn show_reuses_folder_with_other_capitalization() {
        let s = setup();
        fs::create_dir_all(s.shows.join("SHERLOCK")).unwrap();
        write(&s.delivery.join("t00.mkv"), "episode");

        s.library.deliver_show(&sherlock(), &s.delivery).unwrap();

        assert!(
            s.shows
                .join("SHERLOCK")
                .join("Season 01")
                .join("t00.mkv")
                .exists()
        );
        assert!(!s.shows.join("Sherlock").exists());
    }
}
