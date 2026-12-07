#!/bin/sh
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

# Regenerates the platform icon files from wascawy.svg (macOS only: it uses
# macOS's own SVG renderer and iconutil). Run from anywhere:
#   sh apps/wascawy/icons/make-icons.sh
set -eu
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

swiftc -O -o "$tmp/svg2png" svg2png.swift
render() { "$tmp/svg2png" wascawy.svg "$1" "$2"; }

# macOS: .icns from an iconset (16 to 512 at 1x and 2x).
mkdir "$tmp/wascawy.iconset"
for s in 16 32 128 256 512; do
    render "$tmp/wascawy.iconset/icon_${s}x${s}.png" $s
    render "$tmp/wascawy.iconset/icon_${s}x${s}@2x.png" $((s * 2))
done
iconutil -c icns -o wascawy.icns "$tmp/wascawy.iconset"

# Qt's window icon and Linux's hicolor theme.
mkdir -p png
for s in 16 32 48 64 128 256 512; do
    render png/wascawy-$s.png $s
done

# Windows: .ico with PNG entries.
python3 - png/wascawy-16.png png/wascawy-32.png png/wascawy-48.png png/wascawy-64.png \
    png/wascawy-128.png png/wascawy-256.png <<'PY'
import struct, sys
images = [open(p, "rb").read() for p in sys.argv[1:]]
sizes = [int(p.rsplit("-", 1)[1].split(".")[0]) for p in sys.argv[1:]]
out = struct.pack("<HHH", 0, 1, len(images))
offset = 6 + 16 * len(images)
for size, data in zip(sizes, images):
    out += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), offset)
    offset += len(data)
open("wascawy.ico", "wb").write(out + b"".join(images))
PY
python3 svg2vector.py ../android/res
echo "wrote wascawy.icns, wascawy.ico and png/"
