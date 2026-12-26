use log::{debug, info};
use std::{
    fs::{File, read_dir},
    io::{self, Read, Seek, Write},
    path::Path,
};
use zip::{ZipWriter, result::ZipResult, write::SimpleFileOptions};

use crate::progress::{ProgressHandle, Unit};

pub fn zip_folder(
    folder_path: &Path,
    archive: &Path,
    progress: &ProgressHandle,
) -> Result<(), io::Error> {
    info!(
        "Zipping {} into {}",
        folder_path.display(),
        archive.display()
    );
    progress.start("Zipping files", Unit::Bytes);
    let mut tracker = ProgressTracker {
        progress,
        done: 0,
        total: dir_size(folder_path)?,
    };
    // Stored, not deflated: the payload is already-compressed video, so
    // deflating would cost a lot of CPU time for next to no size gain.
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .large_file(true);
    let mut writer = ZipWriter::new(File::create(archive)?);
    add_directory(&mut writer, folder_path, folder_path, options, &mut tracker)?;
    writer.finish()?;
    debug!("Archive written to {}", archive.display());

    Ok(())
}

/// Total size of all files below `path`, the 100% mark for zipping progress.
fn dir_size(path: &Path) -> io::Result<u64> {
    let mut size = 0;
    for entry in read_dir(path)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            size += dir_size(&entry.path())?;
        } else if file_type.is_file() {
            size += entry.metadata()?.len();
        }
    }
    Ok(size)
}

/// Recursively writes everything below `dir` into the archive, with entry
/// names relative to `root`.
fn add_directory<W: Write + Seek>(
    writer: &mut ZipWriter<W>,
    root: &Path,
    dir: &Path,
    options: SimpleFileOptions,
    tracker: &mut ProgressTracker<'_>,
) -> ZipResult<()> {
    for entry in read_dir(dir)? {
        let path = entry?.path();
        let name = entry_name(root, &path);
        if path.is_dir() {
            writer.add_directory(name, options)?;
            add_directory(writer, root, &path, options, tracker)?;
        } else if path.is_file() {
            writer.start_file(name, options)?;
            // Report while copying, not per entry: a main feature is one
            // file of 30+ GB, so per-file updates would sit still for minutes.
            let mut reader = ProgressReader {
                inner: File::open(&path)?,
                tracker: &mut *tracker,
            };
            io::copy(&mut reader, writer)?;
        }
    }
    Ok(())
}

/// Zip entry names always use `/`, whatever the platform's separator is.
fn entry_name(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .expect("entries come from walking below root")
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

struct ProgressTracker<'a> {
    progress: &'a ProgressHandle,
    // bytes of all files copied so far, across entries
    done: u64,
    total: u64,
}

struct ProgressReader<'a, 'b, R> {
    inner: R,
    tracker: &'a mut ProgressTracker<'b>,
}

impl<R: Read> Read for ProgressReader<'_, '_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.tracker.done += n as u64;
        self.tracker
            .progress
            .set(self.tracker.done, self.tracker.total);
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use zip::ZipArchive;

    #[test]
    fn zips_empty_folder_into_empty_archive() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("empty");
        fs::create_dir(&src).unwrap();
        let archive = tmp.path().join("empty.zip");

        let progress = ProgressHandle::default();
        zip_folder(&src, &archive, &progress).unwrap();

        let zip = ZipArchive::new(File::open(&archive).unwrap()).unwrap();
        assert_eq!(zip.len(), 0);
        assert_eq!(progress.snapshot().unwrap().fraction, 0.0);
    }

    #[test]
    fn missing_folder_fails_without_creating_archive() {
        let tmp = tempfile::tempdir().unwrap();
        let archive = tmp.path().join("missing.zip");

        let progress = ProgressHandle::default();
        let err = zip_folder(&tmp.path().join("missing"), &archive, &progress).unwrap_err();

        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        assert!(!archive.exists());
    }

    #[test]
    fn zips_nested_folder_with_relative_names() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("m_test_2024");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("title.mkv"), b"movie").unwrap();
        fs::write(src.join("sub").join("extra.mkv"), b"bonus!").unwrap();
        let archive = tmp.path().join("m_test_2024.zip");

        let progress = ProgressHandle::default();
        zip_folder(&src, &archive, &progress).unwrap();

        let mut zip = ZipArchive::new(File::open(&archive).unwrap()).unwrap();
        let mut names: Vec<String> = zip
            .file_names()
            .map(|name| name.unwrap().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["sub/", "sub/extra.mkv", "title.mkv"]);

        let mut content = String::new();
        zip.by_name("sub/extra.mkv")
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, "bonus!");

        let snapshot = progress.snapshot().unwrap();
        assert_eq!(snapshot.fraction, 1.0);
    }
}
