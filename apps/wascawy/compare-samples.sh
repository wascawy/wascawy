#!/bin/sh
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

# Exports each sample with the GPU renderer and compares it with Mischief's
# own export. Samples come from testdata/ (committed) or samples/ (local
# only: the image* samples hold other people's pictures, paper_texture
# holds Mischief's own paper).
#
#   apps/wascawy/compare-samples.sh [--check] [path/to/wascawy]
#
# --check fails if any PSNR falls more than PSNR_TOLERANCE dB (default 0.5)
# below the expected value in the table (macOS values; Linux CI's software
# OpenGL matches them to within 0.1 dB). On Windows, run it from Git Bash
# with the path to wascawy.exe.
set -eu
cd "$(dirname "$0")/../.."
CHECK=0
if [ "${1:-}" = --check ]; then CHECK=1; shift; fi
APP=${1:-target/wascawy-build/wascawy.app/Contents/MacOS/wascawy}
[ -x "$APP" ] || APP=target/wascawy-build/wascawy
TOL=${PSNR_TOLERANCE:-0.5}
cargo build -q --release -p wascawy-engine --example png-compare
mkdir -p target/gpu-export

# Width x height of a PNG, from its header (bytes 16-23, big-endian).
png_size() {
    od -An -tu1 -j16 -N8 "$1" | awk 'NF { print $1*16777216+$2*65536+$3*256+$4 "x" $5*16777216+$6*65536+$7*256+$8; exit }'
}

failed=0
# art file : Mischief export : expected PSNR (dB) on macOS
for entry in brushes:brushes:51.6 brushes_zoom_pan:brushes_zoom_pan:47.8 shapes:shapes:80.2 \
    shapes_rotated:shapes_rotated:78.3 shape_angle:shape_angle:85.6 shape_drawn_rotated:shape_drawn_rotated:69.2 \
    shape_drawn_rotated_tilted:shape_drawn_rotated_tilted:69.1 zoom_draw:zoom_draw:60.5 \
    zoom_draw_zoomed:zoom_draw_zoomed:55.4 layers:layers_hidden:63.6 layer_order:layer_order:68.7 \
    merge:merge:68.2 cut_paste:cut_paste:46.1 paper_colour:paper_colour:53.4 image:image:37.4 \
    image_no_move:image_no_move:46.4 paper_texture:paper_texture:49.5; do
    art=${entry%%:*}
    rest=${entry#*:}
    png=${rest%%:*}
    expected=${rest#*:}
    dir=
    for d in testdata samples; do
        if [ -f "$d/$art.art" ] && [ -f "$d/$png.png" ]; then dir=$d; break; fi
    done
    [ -n "$dir" ] || continue
    "$APP" --export "$dir/$art.art" "target/gpu-export/$png.png" "$(png_size "$dir/$png.png")" >/dev/null 2>&1
    result=$(./target/release/examples/png-compare "target/gpu-export/$png.png" "$dir/$png.png" "target/gpu-export/$png-diff.png")
    printf '%-28s %s (expected %s)\n' "$png" "$result" "$expected"
    psnr=$(printf '%s\n' "$result" | sed -n 's/.*PSNR \([0-9.inf]*\) dB.*/\1/p')
    if [ "$CHECK" = 1 ] && awk -v p="$psnr" -v e="$expected" -v t="$TOL" 'BEGIN { exit !(p != "inf" && p + 0 < e - t) }'; then
        echo "  FAIL: $png is more than $TOL dB below $expected"
        failed=1
    fi
done
exit $failed
