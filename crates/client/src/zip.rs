use log::{debug, info};
use std::{
    fs::File,
    io::{self, Write},
    path::PathBuf,
};
use zip::{
    ZipWriter,
    result::ZipResult,
    write::{FileOptionExtension, FileOptions, SimpleFileOptions},
};
use zip_extensions::{entry_handler::EntryHandler, zip_writer_extensions::ZipWriterExtensions};

pub async fn zip_folder(
    folder_name: String,
    archive_path: PathBuf,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let file_path = archive_path.join(format!("{}.zip", folder_name));
    let mut path = PathBuf::new();
    path.push(archive_path);
    path.push(folder_name);

    info!("Zipping {} into {}", path.display(), file_path.display());
    let stream_handler = StreamEntryHandler {};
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

struct StreamEntryHandler;

impl<T: FileOptionExtension> EntryHandler<T> for StreamEntryHandler {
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
            io::copy(&mut File::open(entry_path)?, writer)?;
        } else if entry_path.is_dir() {
            writer.add_directory(relative.to_string_lossy(), file_options)?;
        }
        Ok(())
    }
}
