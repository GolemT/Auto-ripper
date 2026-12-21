use log::{debug, info};
use std::{
    cell::Cell,
    fs::{File, read_dir},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use zip::{
    ZipWriter,
    result::ZipResult,
    write::{FileOptionExtension, FileOptions, SimpleFileOptions},
};
use zip_extensions::{entry_handler::EntryHandler, zip_writer_extensions::ZipWriterExtensions};

use crate::progress::{ProgressHandle, Unit};

pub async fn zip_folder(
    folder_name: String,
    archive_path: PathBuf,
    progress: &ProgressHandle,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let file_path = archive_path.join(format!("{}.zip", folder_name));
    let mut path = PathBuf::new();
    path.push(archive_path);
    path.push(folder_name);

    info!("Zipping {} into {}", path.display(), file_path.display());
    progress.start("Zipping files", Unit::Bytes);
    let stream_handler = StreamEntryHandler {
        progress,
        done: Cell::new(0),
        total: dir_size(&path)?,
    };
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .large_file(true);
    let file = File::create(&file_path)?;
    let mut writer = ZipWriter::new(file);
    writer.create_from_directory_with_options(&path, |_| options, &stream_handler)?;
    writer.finish()?;
    debug!("Archive written to {}", file_path.display());

    Ok(file_path)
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

struct StreamEntryHandler<'a> {
    progress: &'a ProgressHandle,
    // bytes of all files copied so far, across entries
    done: Cell<u64>,
    total: u64,
}

impl<T: FileOptionExtension> EntryHandler<T> for StreamEntryHandler<'_> {
    fn handle_entry<W: Write + io::Seek>(
        &self,
        writer: &mut ZipWriter<W>,
        root: &PathBuf,
        entry_path: &PathBuf,
        file_options: FileOptions<T>,
        _buffer: &mut Vec<u8>,
    ) -> ZipResult<()> {
        let relative = entry_path.strip_prefix(root).unwrap();
        if entry_path.is_file() {
            writer.start_file(relative.to_string_lossy(), file_options)?;
            // Report while copying, not per entry: a main feature is one
            // file of 30+ GB, so per-file updates would sit still for minutes.
            let mut reader = ProgressReader {
                inner: File::open(entry_path)?,
                handler: self,
            };
            io::copy(&mut reader, writer)?;
        } else if entry_path.is_dir() {
            writer.add_directory(relative.to_string_lossy(), file_options)?;
        }
        Ok(())
    }
}

struct ProgressReader<'a, 'b, R> {
    inner: R,
    handler: &'a StreamEntryHandler<'b>,
}

impl<R: Read> Read for ProgressReader<'_, '_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        let done = self.handler.done.get() + n as u64;
        self.handler.done.set(done);
        self.handler.progress.set(done, self.handler.total);
        Ok(n)
    }
}
