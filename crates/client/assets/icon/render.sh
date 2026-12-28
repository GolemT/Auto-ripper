#!/usr/bin/env sh
# Renders icon.svg into the files the build uses:
#   icon-128.png  window icon (embedded by src/main.rs)
#   icon.ico      Windows .exe icon (embedded by build.rs), 16 to 256 px
#   icon-256.png  for Linux desktop entries and the README
# Needs rsvg-convert (librsvg) and Python with Pillow.
set -eu
cd "$(dirname "$0")"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

for size in 16 24 32 48 64 128 256; do
    rsvg-convert -w "$size" -h "$size" icon.svg -o "$tmp/$size.png"
done
cp "$tmp/128.png" icon-128.png
cp "$tmp/256.png" icon-256.png
# Pillow stores every size PNG-compressed (Windows Vista and later read
# that), ~10x smaller than ImageMagick's bitmaps. Each size is passed in as
# rendered from the SVG, not scaled down from the largest.
python3 -I - "$tmp" <<'PY'
import sys
from PIL import Image
tmp = sys.argv[1]
sizes = [16, 24, 32, 48, 64, 128, 256]
images = [Image.open(f"{tmp}/{s}.png") for s in sizes]
images[-1].save("icon.ico", sizes=[(s, s) for s in sizes], append_images=images[:-1])
PY

ls -l icon.ico icon-*.png
