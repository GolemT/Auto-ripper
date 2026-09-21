/* The Server Binary
 *
 * Runs as a background process (daemon) that listens to file changes containing the ending .meta. Those
 * files are only send after the zip archives finishes, so we can be sure that the client finished
 * successfully. We need to watch for EOF Signal, not file creation.
 *
 * On Startup the binary should scan the landing folder to work through already existing processes.
 *
 * Once a .meta file appears, the daemon unzips the archive with the same name, transcodes the files
 * via ffmpeg and moves the resulting files into a jellyfin folder.
 *
 * Process is:
 * landing -> staging -> jellyfin
 *
 * On failure, the files should be rolled back to the archive and a note should be taken somewhere. No retry
 * logic, the file gets ignored for the rest of the runtime.
 *
 */

fn main() {
    println!("Hello, world!");
}
