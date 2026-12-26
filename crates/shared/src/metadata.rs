use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Movie, Show};

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "type")]
pub enum ArchiveMetadata {
    Movie(Movie),
    Show(Show),
}

pub fn create_meta_file(path: &Path, metadata: &ArchiveMetadata) -> Result<(), anyhow::Error> {
    let json = serde_json::to_string_pretty(metadata)?;
    std::fs::write(path, json)?;
    Ok(())
}

pub fn read_meta_file(path: &Path) -> Result<ArchiveMetadata, anyhow::Error> {
    let contents = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(&contents)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs::write, io};
    use tempfile::tempdir;

    #[test]
    fn creates_movie_metadata_file_and_reads_them() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("temp.meta");
        let metadata = ArchiveMetadata::Movie(Movie {
            title: String::from("Test Movie"),
            release_year: 2019,
        });
        create_meta_file(&path, &metadata).unwrap();

        let result = read_meta_file(&path).unwrap();
        assert_eq!(result, metadata);
    }

    #[test]
    fn creates_show_metadata_file_and_reads_them() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("temp.meta");
        let metadata = ArchiveMetadata::Show(Show {
            title: String::from("Test Movie"),
            release_year: 2019,
            season: 1,
            disk: 1,
        });
        create_meta_file(&path, &metadata).unwrap();

        let result = read_meta_file(&path).unwrap();
        assert_eq!(result, metadata);
    }

    #[test]
    fn create_fails_on_non_existing_folder() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("non_existing_folder").join("temp.meta");
        let metadata = ArchiveMetadata::Show(Show {
            title: String::from("Test Movie"),
            release_year: 2019,
            season: 1,
            disk: 1,
        });

        // Intentionally dont write a meta file before checking
        let result = create_meta_file(&path, &metadata);
        let err = result.unwrap_err();
        let io_err = err.downcast_ref::<std::io::Error>().unwrap();
        assert_eq!(io::ErrorKind::NotFound, io_err.kind());
    }

    #[test]
    fn read_fails_on_invalid_path() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("temp.meta");

        // Intentionally dont write a meta file before checking
        let result = read_meta_file(&path);
        let err = result.unwrap_err();
        let io_err = err.downcast_ref::<std::io::Error>().unwrap();
        assert_eq!(io::ErrorKind::NotFound, io_err.kind());
    }

    #[test]
    fn read_fails_on_invalid_json() {
        // Create an incomplete json
        // Example for this case: Connection severed during write, programm crashed
        let input = String::from("{ \n  \"title\": \"Test movie\" ");
        let dir = tempdir().unwrap();
        let path = dir.path().join("temp.meta");
        write(&path, input).unwrap();

        let result = read_meta_file(&path);
        let err = result.unwrap_err();
        assert!(serde_json::Error::is_eof(err.downcast_ref().unwrap()));
    }

    #[test]
    fn read_fails_on_invalid_data() {
        // Data is incomplete for show, but complete for movie
        let input = String::from(
            "{ \n  \"type\": \"Show\",\n  \"title\": \"Test movie\",\n\"release_year\": 2019\n} ",
        );
        let dir = tempdir().unwrap();
        let path = dir.path().join("temp.meta");
        write(&path, input).unwrap();

        let result = read_meta_file(&path);
        let err = result.unwrap_err();
        assert!(serde_json::Error::is_data(err.downcast_ref().unwrap()));
    }
}
