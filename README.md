# Auto-ripper

Rips physical DVDs/Blu-rays on a client machine and gets them into a Jellyfin
library, hands-off after the disc goes in. A GUI **client** (Windows/Linux)
rips the disc, zips the output, and ships it over Tailscale to a **server**
daemon running on the Jellyfin box, which unzips, transcodes, and files the
result into the library.

## Design principle: thin client, smart server

The client is meant to be usable by non-technical people: insert a disc, type
a title, press start. Anything that isn't UI — naming, episode detection,
transcoding, library integration, notifications — belongs on the server,
where it can be changed and fixed in one place without shipping a new client
to everyone.

## Architecture

```
client (rip + zip)  --SFTP over Tailscale-->  server (unzip + transcode + move)
```

- **client** (`crates/client`): egui GUI. Settings, the disc form, progress
  display, self-update. Thin wrapper around `ripper-core`.
- **ripper-core** (`crates/ripper-core`): the client's actual work — MakeMKV
  (`mkv.rs`), zipping (`zip.rs`), SFTP upload and Tailscale (`networking.rs`),
  first-run dependency install (`installer.rs`).
- **server** (`crates/server`): background daemon on the Jellyfin host.
  Watches `landing` for finished uploads, then runs each archive through
  `landing -> staging -> delivery -> jellyfin` (unzip, ffmpeg transcode, move
  into the Jellyfin library).
- **shared** (`crates/shared`): the `ArchiveMetadata`/`Movie`/`Show` types,
  `.meta` file (de)serialization, and logging setup, used by both sides.

## Client

### What a run does

1. **Rip**: scans the disc with `makemkvcon info`, skips "play all" titles
   (a title that just strings together other titles on the disc), and rips
   the rest to `.mkv`. If the scan fails, it rips every title.
2. **Zip**: packs the rip folder into an uncompressed (stored) zip. The video
   is already compressed, so deflating would cost CPU time and save almost
   nothing.
3. **Send**: uploads the zip, then the `.meta` file, over SFTP.
4. Deletes its local files once the upload has succeeded. When a run ends,
   the window flashes in the taskbar and a sound plays.

The local folder/archive name is built from the form:
`m_<title>_<year>` for movies, `s_<title>_<year>_S<season>_Disk<disk>` for
shows, with the title reduced to lowercase letters, digits and `_`.

### Configuration

There are no compile-time secrets. On first launch the client shows a
settings screen and writes `config.toml`:

| Field | Meaning |
|---|---|
| Address / Port | the server's Tailscale name or IP, SSH port (default 22) |
| User / Password | SFTP login |
| Host key fingerprint | the server's SSH host key, `SHA256:…`. Connections presenting any other key are refused before the password is sent. Get it on the server with `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub` |
| Remote directory | where uploads go, i.e. the server's `landing` directory |
| Tailscale auth key | `tskey-auth-…`, for non-interactive `tailscale up` |

Locations (from the `directories` crate):

| | Linux | Windows |
|---|---|---|
| Config | `~/.config/auto-ripper/config.toml` (mode 0600) | `%APPDATA%\auto-ripper\config\config.toml` |
| Rip staging | `~/.local/share/auto-ripper/staging/` | `%LOCALAPPDATA%\auto-ripper\data\staging\` |
| Logs | `~/.local/share/auto-ripper/logs/` (one file per launch) | `%LOCALAPPDATA%\auto-ripper\data\logs\` |

### First run: dependencies

`installer::setup()` runs on every start and installs what's missing:

- **Linux**: Tailscale via its `install.sh`, then `sudo tailscale set
  --operator=<user>` so later `tailscale` calls need no root. MakeMKV via
  `flatpak install --user flathub com.makemkv.MakeMKV`.
- **Windows**: Tailscale MSI (elevated via UAC), MakeMKV via `winget`.

### Tailscale

- The client runs `tailscale up --auth-key=<key>` on every start and
  `tailscale down` on exit. The auth key makes `up` non-interactive; plain
  `tailscale up` would wait forever for a browser login nobody sees.
- On Linux, `up` also restates `--operator=<user>`: `up` refuses to run
  unless every non-default preference is repeated.
- Windows has no equivalent of the operator grant
  ([tailscale#2791](https://github.com/tailscale/tailscale/issues/2791)), so
  every `up`/`down` raises a UAC prompt.

### MakeMKV on Linux (Flatpak)

`makemkvcon` lives inside the Flatpak sandbox, not on `$PATH`. The client
runs it as:

```
flatpak run --command=makemkvcon --filesystem=<staging dir> com.makemkv.MakeMKV [args]
```

The `--filesystem` grant is needed because the sandbox can only write to
`~/Videos` by default. To run it by hand outside the client, grant the folder
yourself:

```
flatpak override --user --filesystem=/path/to/staging com.makemkv.MakeMKV
flatpak info --show-permissions com.makemkv.MakeMKV   # check current grants
```

### Self-update

On start the client checks the project's GitLab releases for a newer
`client-v<semver>` tag (pre-releases are ignored). Updating downloads the
binary for the platform, checks it against the release's `SHA256SUMS`, and
replaces the running executable; it takes effect on the next start. Updating
is disabled while a rip is running.

### Demo mode (debug builds only)

`AUTO_RIPPER_DEMO=1 cargo run -p client` fakes rip/zip/upload and updates,
so the GUI can be checked without a drive, MakeMKV, Tailscale or a server.
`AUTO_RIPPER_DEMO=error` makes the upload fail halfway. Release builds
ignore the variable.

## Upload protocol: the `.meta` handshake

For each rip, the client uploads two files to the remote directory, in this
order:

1. `<name>.zip` — the archive itself.
2. `<name>.zip.meta` — a small JSON file describing the content, written and
   sent **only after** the zip upload has fully succeeded:

   ```json
   { "type": "Movie", "title": "Inception", "release_year": 2010 }
   { "type": "Show", "title": "Sherlock", "release_year": 2010, "season": 1, "disk": 2 }
   ```

The server treats the arrival of a `.meta` file as the signal that the
archive is complete and safe to process; it never needs to inspect the
(possibly still being written) `.zip` itself. This only works because the
upload order is a real invariant: don't change the client to send `.meta`
first, or the server will unzip partial archives.

On the server side this means:

- It watches for the file being **closed after write**
  (`AccessKind::Close(Write)`), not for file *creation*: SFTP writes arrive
  as a stream of chunks, so a create/modify watch can fire on a half-uploaded
  file.
- At startup it scans `landing` for `.meta` files already there before
  handling live events, so archives uploaded while the daemon was down aren't
  skipped forever.

## Server

### Directory layout

Everything lives under `/home/jellyfin` (hardcoded for now):

| Directory | Role | Created by |
|---|---|---|
| `landing/` | uploads arrive here (the client's remote directory) | **you** |
| `staging/<name>/` | the unzipped archive | daemon |
| `delivery/<name>/` | ffmpeg output, before it goes into the library | daemon |
| `unresolved/` | failed jobs: `.zip`, `.meta` and a `.log` of the run | **you** |
| `movies/`, `shows/` | the Jellyfin libraries | daemon / Jellyfin |

`landing` and `unresolved` must exist before the daemon starts.

### Pipeline

1. Read `.meta` and sanitize the title, once; every later step uses the
   sanitized title (see Titles below).
2. Unzip `landing/<name>.zip` into `staging/<name>/`.
3. Check for duplicates, before transcoding, so a duplicate never costs a
   transcode (see Duplicates below).
4. Transcode every file into `delivery/<name>/`:
   `ffmpeg -map 0 -c:v libx265 -preset slow -crf 18 -c:a copy -c:s copy`,
   keeping chapters and metadata. Audio and subtitle tracks are copied
   unchanged.
5. Move the result into the library:
   - **Movie**: the largest file becomes
     `movies/<Title> (<Year>)/<Title> (<Year>).mkv`, every other file goes
     to `extras/` inside that folder.
   - **Show**: all files go to `shows/<Title>/Season <NN>/` under their
     original MakeMKV file names (see Known limitations).

   Nothing in the library is ever overwritten by a move. If any move fails,
   the moves already done are reversed, so the library never holds half a
   delivery.
6. Delete the sources: `.zip` and `.meta` in `landing`, and the `staging`
   and `delivery` directories.

Jobs run one at a time, in the order the `.meta` files arrive.

`delivery` exists so a file that ffmpeg is still writing is never visible in
the live Jellyfin library.

### Titles

Titles from `.meta` are made safe to use as a single folder name
(`crates/server/src/sanitize.rs`), changing as little as possible so
Jellyfin still matches them:

- `/` and `\` become `-`: `AC/DC: Live` -> `AC-DC: Live`
- control characters become spaces, repeated whitespace collapses
- leading dots, dashes and spaces are trimmed, so a title can't be `..` or
  a hidden folder

Everything else, including `:`, `'` and letters like `é`, is kept. A title
that ends up empty fails the job.

### Duplicates

Existing folders are matched ignoring case, since Jellyfin treats
`inception (2010)` and `Inception (2010)` as the same title.

- **Movie already in the library**: `ffprobe` compares the resolution of
  the new rip's largest file with the library copy's main file. Only a
  higher resolution replaces it; same or lower, and the new rip is deleted
  without transcoding (the job counts as done, not as failed). If the
  library copy can't be read, it's replaced.

  Replacing moves the old folder aside into `delivery/<name>.replaced` and
  only deletes it once the new copy is in place; if delivery fails, the old
  folder is moved back.
- **Show**: if any of the disc's files already exists in the season folder,
  the job fails into `unresolved` before transcoding. A show folder that
  exists with different capitalization is reused.

### Failure handling: the `unresolved` folder

When a job fails anywhere in the pipeline, its `staging`/`delivery`
directories are removed, and its `.zip` + `.meta` are moved into
`unresolved/`. The log lines of that run are saved next to them as
`<name>.log`.

- **No automatic retries.** A failure is treated as something that needs a
  human look (bad metadata, a corrupt zip, ffmpeg choking on a codec), not as
  transient, so the daemon won't retry the same archive on every restart.
- **The move is the persisted "don't retry" state.** There's no separate
  ignore list: an archive is either queued (`landing`), in progress
  (`staging`/`delivery`), delivered (the library), or parked in
  `unresolved`.
- **To retry a job**, fix the cause and move the `.zip` back into `landing`,
  then the `.meta` (in that order, so the close-write event fires on the
  `.meta`).

Nothing alerts you to new entries in `unresolved/` yet; check it
periodically.

### Crash recovery

- A job interrupted mid-run still has its archive in `landing`, so the
  startup scan processes it again from the start, overwriting whatever it
  left in `staging`/`delivery`.
- A job killed after delivering but before cleaning up leaves
  `staging`/`delivery` directories with no archive left in `landing`. These
  are removed at startup.
- A `delivery/<name>.replaced` folder left behind is removed by the same
  sweep. The daemon would have to die in the moment between moving the old
  movie aside and moving the new one in (both plain renames) for that to
  lose a movie; the archive is then still in `landing` and gets delivered
  again on restart.

### Logging

The daemon logs to stdout, so under systemd everything ends up in journald:
`journalctl -u auto-ripper`. Set `AUTO_RIPPER_LOG_LEVEL` (`error`, `warn`,
`info`, `debug`, `trace`; default `info`) to change the level.

### Known limitations

- **Show episodes are not renamed.** Files keep MakeMKV's names
  (`<disc name>_t00.mkv`), which Jellyfin can't map to episode numbers, and
  a disc whose file names are already in the season folder is rejected as
  a duplicate. The `disk` field is sent but not used yet.
- Paths and ffmpeg settings are hardcoded; there's no hardware encoding.
- No library refresh is triggered in Jellyfin; it picks new files up on its
  next scan.

## Building

### Release profiles

Profiles live in the workspace root `Cargo.toml`; Cargo ignores `[profile.*]`
sections in member crates.

- `release`: optimized for size (`opt-level = "z"`, LTO, stripped). Used for
  the client, which end users download and auto-update.
- `release-server`: inherits `release` but optimizes for speed
  (`opt-level = 3`, fat LTO). Used for the server.

### Client

```
# Linux
cargo build --release -p client
# -> target/release/client

# Windows (cross-compiled from Linux)
rustup target add x86_64-pc-windows-gnu
sudo pacman -S mingw-w64-gcc
cargo build --release -p client --target x86_64-pc-windows-gnu
# -> target/x86_64-pc-windows-gnu/release/client.exe
```

### Server

```
cargo build --profile release-server -p server
# -> target/release-server/server
```

## Deploying the server

The Jellyfin host needs `ffmpeg` (with `libx265`) and `ffprobe`, an SSH server with
SFTP, and Tailscale. The SFTP user must be able to write to `landing/`.

```
sudo install -m 755 target/release-server/server /usr/local/bin/auto-ripper
sudo install -m 644 auto-ripper.service /etc/systemd/system/
sudo -u jellyfin mkdir -p /home/jellyfin/landing /home/jellyfin/unresolved
sudo systemctl daemon-reload
sudo systemctl enable --now auto-ripper
```

The unit runs as `jellyfin`, can only write below `/home/jellyfin/`, and is
restarted on failure.

## CI / releases

`.gitlab-ci.yml` runs on merge requests and on `main`:

- **scan**: `cargo audit`, `gitleaks`
- **lint**: `cargo fmt --check`, `cargo clippy`
- **test**: `cargo test --workspace`
- **build**: the Linux and Windows clients
- **release** (on `main`, only if the tag doesn't exist yet): tags
  `client-v<version>` from `crates/client/Cargo.toml`, uploads both binaries
  and `SHA256SUMS` to the package registry, and creates a GitLab release,
  which the clients then pick up as an update.

To release a new client, bump `version` in `crates/client/Cargo.toml` and
merge to `main`. CI does not build or release the server.
