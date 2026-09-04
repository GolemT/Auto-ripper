use std::path::PathBuf;
use zip::write::SimpleFileOptions;
use zip_extensions::zip_writer::zip_create_from_directory_with_options;

pub async fn zip_folder(
    folder_name: String,
    archive_path: PathBuf,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let file_path = archive_path.join(format!("{}.zip", folder_name));
    let mut path = PathBuf::new();
    path.push(archive_path);
    path.push(folder_name);

    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip_create_from_directory_with_options(&file_path, &path, |_| options)?;

    Ok(file_path)
}
