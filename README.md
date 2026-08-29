# auto-ripper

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

### Windows cross-compile toolchain

```
rustup target add x86_64-pc-windows-gnu
sudo pacman -S mingw-w64-gcc
```

## Building

```
# Linux (native)
cargo build -p client
cargo build -p server

# Windows (cross-compiled from Linux)
cargo build --release -p client --target x86_64-pc-windows-gnu
```

Windows output: `target/x86_64-pc-windows-gnu/release/client.exe`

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
