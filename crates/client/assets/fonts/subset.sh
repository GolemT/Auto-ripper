#!/usr/bin/env sh
# Regenerates the bundled fonts: JetBrainsMono Nerd Font cut down to text
# plus exactly the icons used in src/theme.rs. The full fonts are ~2.5 MB
# each, almost all of it icons; this keeps the binary (and the repo) small.
#
# Rerun after adding an icon to theme.rs:
#   crates/client/assets/fonts/subset.sh [dir with the full fonts]
#
# Needs pyftsubset (fontTools: `pacman -S python-fonttools` /
# `pip install fonttools`) and the full fonts, by default from the Arch
# package ttf-jetbrains-mono-nerd. Elsewhere, unpack JetBrainsMono.zip from
# https://github.com/ryanoasis/nerd-fonts/releases and pass its folder.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
src=${1:-/usr/share/fonts/TTF}
theme="$here/../../src/theme.rs"

# Every `\u{...}` escape in theme.rs is a glyph we draw.
icons=$(grep -o '\\u{[0-9a-fA-F]*}' "$theme" | sed 's/\\u{\(.*\)}/U+\1/' | sort -u | paste -sd, -)

# Latin incl. extended (Amélie, Æon Flux), Greek, Cyrillic, punctuation,
# currency, arrows, box drawing and geometric shapes.
text="U+0020-007E,U+00A0-024F,U+0370-03FF,U+0400-04FF,U+2000-206F,U+20A0-20CF,U+2190-21FF,U+2500-25FF"

for weight in Regular Bold; do
    # egui does no text shaping or hinting, so neither is worth keeping.
    pyftsubset "$src/JetBrainsMonoNerdFont-$weight.ttf" \
        --unicodes="$text,$icons" \
        --layout-features='' \
        --no-hinting \
        --desubroutinize \
        --output-file="$here/JetBrainsMonoNerdFont-$weight.subset.ttf"
done

ls -l "$here"/*.subset.ttf
