use anyhow::bail;
use shared::{ArchiveMetadata, Movie, Show};

/// Returns `metadata` with its title made safe to use as one path component.
/// Called once, right after reading the `.meta` file, so everything after it
/// (duplicate checks, library paths, logs) works with the same name.
pub fn sanitize_metadata(metadata: ArchiveMetadata) -> anyhow::Result<ArchiveMetadata> {
    Ok(match metadata {
        ArchiveMetadata::Movie(m) => ArchiveMetadata::Movie(Movie {
            title: sanitize_title(&m.title)?,
            ..m
        }),
        ArchiveMetadata::Show(s) => ArchiveMetadata::Show(Show {
            title: sanitize_title(&s.title)?,
            ..s
        }),
    })
}

/// Turns a title into a name that is exactly one path component, while
/// changing as little as possible so Jellyfin still matches it against its
/// metadata providers:
///
/// - `/` and `\` become `-` (`AC/DC` -> `AC-DC`): Linux file names can't
///   contain `/` at all, and `\` is a separator for anyone opening the
///   library from Windows.
/// - Control characters (newlines, tabs, ...) become spaces, then runs of
///   whitespace collapse into one space.
/// - Leading dots, dashes and whitespace are trimmed, so the result can never
///   be `.`/`..` or a hidden file; trailing whitespace is trimmed too.
///
/// Everything else, including `:`, `'` and non-ASCII letters like `é`, is
/// kept: Linux allows them, and Jellyfin matches titles better with them.
/// Fails if nothing is left.
pub fn sanitize_title(title: &str) -> anyhow::Result<String> {
    let replaced: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let collapsed = replaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_start_matches(['.', '-', ' ']).trim_end();
    if trimmed.is_empty() {
        bail!("Title {title:?} is empty after removing characters unsafe for file names");
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_path_separators() {
        assert_eq!(
            sanitize_title("AC/DC: The Official Tour").unwrap(),
            "AC-DC: The Official Tour"
        );
        assert_eq!(sanitize_title(r"Back\Slash").unwrap(), "Back-Slash");
    }

    #[test]
    fn keeps_normal_titles_unchanged() {
        for title in [
            "Amélie",
            "Ocean's Eleven",
            "S.W.A.T.",
            "Mission: Impossible",
        ] {
            assert_eq!(sanitize_title(title).unwrap(), title);
        }
    }

    #[test]
    fn cannot_escape_the_library_folder() {
        assert_eq!(sanitize_title("../../etc").unwrap(), "etc");
        assert_eq!(sanitize_title(".hidden").unwrap(), "hidden");
        assert!(sanitize_title("..").is_err());
        assert!(sanitize_title("/").is_err());
    }

    #[test]
    fn collapses_whitespace_and_control_characters() {
        assert_eq!(
            sanitize_title("  The\tMatrix \n Reloaded  ").unwrap(),
            "The Matrix Reloaded"
        );
    }

    #[test]
    fn rejects_empty_titles() {
        assert!(sanitize_title("").is_err());
        assert!(sanitize_title("   ").is_err());
    }

    #[test]
    fn sanitizes_movie_and_show_metadata() {
        let movie = ArchiveMetadata::Movie(Movie {
            title: "AC/DC".into(),
            release_year: 1991,
        });
        assert_eq!(
            sanitize_metadata(movie).unwrap(),
            ArchiveMetadata::Movie(Movie {
                title: "AC-DC".into(),
                release_year: 1991,
            })
        );

        let show = ArchiveMetadata::Show(Show {
            title: "../Show".into(),
            release_year: 2010,
            season: 1,
            disk: 2,
        });
        assert_eq!(
            sanitize_metadata(show).unwrap(),
            ArchiveMetadata::Show(Show {
                title: "Show".into(),
                release_year: 2010,
                season: 1,
                disk: 2,
            })
        );
    }
}
