# Auto-ripper

Rips physical DVDs/BluRays on a client machine and gets them into a Jellyfin
library, hands-off after the disc goes in. A GUI **client** (Windows/Linux)
rips the disc, zips the output, and ships it over Tailscale to a **server**
daemon running on the Jellyfin box, which unzips, transcodes, and files the
result into the library.

## Architecture

```
client (rip + zip)  --SFTP over Tailscale-->  server (unzip + transcode + move)
```

- **client** (`crates/client`): GUI app (egui). Drives MakeMKV to rip the
  inserted disc to `.mkv`, zips the output folder, and uploads it to the
  server's `landing` directory over Tailscale/SFTP. See
  `crates/client/src/{mkv,zip,networking,installer}.rs`.
- **server** (`crates/server`): background daemon on the Jellyfin host.
  Watches `landing` for finished uploads, then runs each archive through
  `landing -> staging -> delivery -> jellyfin` (unzip, ffmpeg transcode, move into the
  Jellyfin library). Currently unimplemented beyond the design comment in
  `crates/server/src/main.rs`.
- **shared** (`crates/shared`): the `ArchiveMetadata`/`Movie`/`Show` types and
  `.meta` file (de)serialization, used by both sides.

### Upload protocol / the `.meta` handshake

For each rip, the client uploads two files to `/home/jellyfin/landing/`, in
this order:

1. `<name>.zip` — the archive itself.
2. `<name>.zip.meta` — a small JSON file (title/year, and season/disk for
   shows) describing the content, written and sent **only after** the zip
   upload has fully succeeded.

The server treats `.meta` file arrival as the "this archive is complete and
safe to process" signal — it never needs to inspect the (possibly still
being written) `.zip` itself. This only works because the client's upload
order is a real invariant: don't change the client to send `.meta` first, or
the server will unzip partial archives.

Two consequences for the server implementation:

- Watch for the file being **closed after write**, not file *creation* —
  SFTP writes arrive as a stream of chunks, so a create/modify-only watch can
  fire on a half-uploaded file.
- Scan `landing` once at startup for pre-existing `.meta` files before
  subscribing to live filesystem events, so archives uploaded while the
  daemon was down (or from a previous crash) aren't silently skipped forever.

### Failure handling: the `unresolved` folder

When a job fails anywhere in the `landing -> staging -> jellyfin` pipeline,
its archive (`.zip` + `.meta`) is moved into an `unresolved` directory
instead of being retried or left in place.

- **No automatic retries.** A failure is treated as something that needs a
  human look (bad metadata, a corrupt zip, ffmpeg choking on some codec,
  etc.) rather than as transient, so the daemon won't keep re-attempting the
  same archive on every restart or poll cycle.
- **The move is the persisted "don't retry" state.** There's no separate
  ignore-list to keep in sync with the filesystem or reload on startup — an
  archive is either still queued (`landing`), in progress (`staging`),
  delivered (the Jellyfin library), or parked in `unresolved`. No in-memory
  state to lose on crash/restart.
- **`unresolved` doubles as the failure inbox.** Checking it periodically
  (nothing automated yet) is how failures get noticed; fixing the underlying
  issue and moving the archive back into `landing` is how a job gets
  manually retried.

### Delivery: the `delivery` folder

`ffmpeg`'s transcoded output is written into a `delivery` directory, not
directly into the Jellyfin library. Publishing is a final move from
`delivery` into the actual Jellyfin folder (per the naming convention
below) — `delivery` exists so a transcode-in-progress file is never visible
inside the live Jellyfin library while it's still being written.

### Retention: sources are deleted once delivery completes

Once the transcoded file has been moved out of `delivery` into the Jellyfin
library, the sources that produced it are deleted:

- the original `.zip` and `.zip.meta` in `landing`
- the unzipped archive in `staging`

The transcoded file itself is never explicitly deleted — moving it into the
Jellyfin library already removes it from `delivery`, so there's nothing left
to clean up there.

### Server daemon: open design questions

The pipeline shape (`landing -> staging -> delivery -> jellyfin`, no
retries, quarantine on failure, sources deleted after delivery) is decided;
the following aren't nailed down yet and are worth resolving before/while
implementing:

- **Claiming an archive**: moving a `.meta`+`.zip` pair from `landing` into a
  uniquely-named `staging` subdirectory (an atomic rename) doubles as the
  "don't process this twice" lock — useful now for restart-safety, and later
  if the daemon grows a worker pool for parallel transcodes.
- **Crash recovery for `staging`**: what happens to a job that was mid-way
  through `staging` when the daemon died? It should probably be treated the
  same as any other failure on next startup rather than silently
  reprocessed or left as an orphaned directory.
- **Jellyfin naming convention**: `ArchiveMetadata` has everything needed
  (title, year, season/disk) to build Jellyfin's expected folder layout —
  this mapping still needs to be written.

## Setup (Linux dev machine)

### MakeMKV (Linux, via Flatpak)

```
flatpak install flathub com.makemkv.MakeMKV
```

`makemkvcon` is *inside* the Flatpak sandbox, not on `$PATH`. Invoke it via:

```
flatpak run --command=makemkvcon com.makemkv.MakeMKV [args]
```

The Flatpak's default filesystem permissions only allow writing to `~/Videos`
(`xdg-videos`), `~/.config/kdeglobals` (read-only), and `~/.MakeMKV`. Any other
destination folder (e.g. a project-local `staging/` dir) needs to be granted
explicitly:

```
flatpak override --user --filesystem=/path/to/staging com.makemkv.MakeMKV
```

Check current grants with:

```
flatpak info --show-permissions com.makemkv.MakeMKV
```

The client's own `installer::setup()` (`crates/client/src/installer.rs`) does
this Flatpak install automatically on first run (also handles Tailscale
install + operator grant) — the manual steps above are only needed for
dev-machine testing outside the built client.

### Windows cross-compile toolchain

```
rustup target add x86_64-pc-windows-gnu
sudo pacman -S mingw-w64-gcc
```

## Building

The client bakes three secrets into the binary at **compile time** via
`env!(...)` in `crates/client/src/networking.rs` — the build fails outright
if any are unset:

- `ADDRESS` — the server's Tailscale address.
- `PASSWORD` — SFTP login password.
- `TS_KEY` — Tailscale auth key, used for non-interactive `tailscale up`.

```
# Linux (native)
ADDRESS=... PASSWORD=... TS_KEY=... cargo build -p client
cargo build -p server   # server doesn't need the above — no networking yet

# Windows (cross-compiled from Linux)
ADDRESS=... PASSWORD=... TS_KEY=... cargo build --release -p client --target x86_64-pc-windows-gnu
```

Windows output: `target/x86_64-pc-windows-gnu/release/client.exe`

`.gitlab-ci.yml` only explicitly checks `TS_KEY` before building — `ADDRESS`
and `PASSWORD` are also required, they just fail at the `env!` macro instead
of with a friendly early message if missing.

## Tailscale networking

The client and server talk over a private Tailscale network rather than
being exposed directly:

- The client calls `tailscale up --auth-key=<TS_KEY> --operator=<user>` on
  every startup (`networking::start_connection_tailscale`) — the auth key
  makes this non-interactive, which matters because plain `tailscale up`
  triggers a browser login flow that would hang forever on a headless/first
  run with no way to see the prompt.
- `--operator=<user>` (granted once at install time via
  `installer::grant_tailscale_operator`, and re-asserted on every `up` call)
  lets the app run `tailscale` commands as a normal user afterwards — no
  `sudo` needed at runtime on Linux.
- Windows has no equivalent operator grant (no way to give a non-admin user
  permanent control of the Tailscale service), so every `tailscale up`/`down`
  call on Windows elevates via a UAC prompt (`Start-Process -Verb RunAs`) —
  expect a UAC popup each time the client starts/stops.
- Actual file transfer is SFTP over the Tailscale link (`russh`/`russh-sftp`
  in `networking::send_data`), not a custom protocol.
- Host key verification is currently stubbed to always accept
  (`ClientHandler::check_server_key` in `networking.rs`) — fine on a private
  Tailscale-only network, but a known gap if this ever needs to be hardened.

## Reliance on MakeMKV and ffmpeg

Two external tools do the actual media work; neither is reimplemented here.

**MakeMKV** (client side, `crates/client/src/mkv.rs`) rips and decrypts the
inserted disc to `.mkv`. It's invoked as a plain subprocess
(`flatpak run --command=makemkvcon ...` on Linux, the `.exe` directly on
Windows) with `disc:0 all` — i.e. it always reads whichever disc is in the
*first* drive and rips every title on it. No separate DVD/BluRay decryption
library (`libdvdcss`, `libaacs`) is needed — MakeMKV handles both internally.

**ffmpeg** (server side, not yet implemented) will transcode the ripped
`.mkv` files into whatever format/codec the Jellyfin library expects. Decided
to spawn the `ffmpeg` CLI directly (`std::process::Command`, matching the
pattern already used for MakeMKV/Tailscale) rather than pull in an FFI
wrapper crate like `ffmpeg-next`: no frame-level access is needed for a fixed
transcode preset, and the CLI's `-progress pipe:1` gives an easy line-based
progress feed without linking against libavcodec/libavformat on the server
host. The server assumes `ffmpeg` is already installed on the host; unlike
MakeMKV/Tailscale on the client, there's no auto-install step for it.

### BluRay vs DVD

Both are handled by the same MakeMKV command (`disc:0 all`) — there's no
per-format branching in the client. A few differences still matter
operationally:

- **Size and rip/transcode time**: a DVD is typically 4.7–8.5 GB; a BluRay is
  commonly 25–50 GB, and 4K UHD BluRay can run up to ~100 GB. This directly
  drives `staging` disk space requirements on both the client and the
  server, and how long each pipeline stage (rip, zip, upload, transcode)
  takes — plan capacity around BluRay/UHD sizes, not DVD ones.
- **MakeMKV's key expiry**: MakeMKV is beta software with a free key that
  expires periodically (roughly monthly) and must be updated
  (`flatpak update com.makemkv.MakeMKV` generally pulls a current key). An
  expired key can cause rips to fail on *newer* discs' encryption while
  older discs keep working — a MakeMKV auth/key error is the first thing to
  check if only some discs start failing to rip.
- **4K UHD BluRay** has additional protection (AACS2) and stricter
  drive/firmware requirements than standard BluRay or DVD; it isn't
  guaranteed to work the same way, and hasn't been specifically tested
  against this pipeline.

## Useful makemkvcon commands (manual testing)

List drives + scan titles on disc 0:

```
flatpak run --command=makemkvcon com.makemkv.MakeMKV -r info disc:0
```

Rip every title on disc 0 to a folder (folder must already exist, and must be
covered by the Flatpak's filesystem permissions — see above):

```
flatpak run --command=makemkvcon com.makemkv.MakeMKV -r mkv disc:0 all ~/Videos/staging/
```

Rip a single title (title ID from the `TINFO:` lines in the `info` output):

```
flatpak run --command=makemkvcon com.makemkv.MakeMKV -r mkv disc:0 <title-id> ~/Videos/staging/
```

On Windows, same commands but calling the binary directly (no flatpak
wrapper), typically at:

```
"C:\Program Files (x86)\MakeMKV\makemkvcon64.exe" -r info disc:0
```

## Testing the Windows binary in WinBoat

WinBoat (Windows-in-a-container via Docker/QEMU) does not yet have GUI support
for optical drive passthrough — expect `disc:0` lookups to fail there, which
is fine for testing everything except actual physical disc reads. Instead,
test against a source that doesn't need drive passthrough:

- `iso:<path>` — an ISO image
- `file:<folder>` — an already-extracted VIDEO_TS/BDMV folder

Share a host folder containing one of these into the WinBoat VM and point the
binary at it instead of `disc:0` to validate the rest of the pipeline.

## Known non-fatal MakeMKV warnings

`Scsi error - ILLEGAL REQUEST:READ OF SCRAMBLED SECTOR WITHOUT AUTHENTICATION`
can appear during scanning/ripping and does **not** necessarily mean the
operation failed — MakeMKV logs it as a warning (`MSG:` line) and continues.
Check `output.status.success()` (and ideally parse `MSG:` codes from stdout,
not just stderr — makemkvcon's diagnostic output goes to stdout in robot
mode) rather than assuming any warning text means failure.
