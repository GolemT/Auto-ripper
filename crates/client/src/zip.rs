use std::fs::File;
use std::path::PathBuf;
use zip::ZipWriter;
use zip_extensions::zip_writer_extensions::ZipWriterExtensions;

pub async fn zip_folder(
    folder_name: String,
    archive_path: PathBuf,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let file_path = archive_path.join(format!("{}.zip", folder_name));
    let file = File::create(&file_path)?;
    let mut zip = ZipWriter::new(file);
    let mut path = PathBuf::new();
    path.push(archive_path);
    path.push(folder_name);
    zip.create_from_directory(&path)?;

    Ok(file_path)
}
