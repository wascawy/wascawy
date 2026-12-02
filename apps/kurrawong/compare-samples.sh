#!/bin/sh
# Exports each sample with the GPU renderer and compares it with Mischief's
# own export (samples/ holds personal files and isn't committed).
#
#   apps/kurrawong/compare-samples.sh [path/to/kurrawong]
set -eu
cd "$(dirname "$0")/../.."
APP=${1:-target/kurrawong-build/kurrawong.app/Contents/MacOS/kurrawong}
[ -x "$APP" ] || APP=target/kurrawong-build/kurrawong
cargo build -q --release -p kurrawong-engine --example png-compare
mkdir -p target/gpu-export
# art file : Mischief export (both in samples/)
for pair in brushes:brushes brushes_zoom_pan:brushes_zoom_pan shapes:shapes shapes_rotated:shapes_rotated \
    shape_drawn_rotated:shape_drawn_rotated shape_drawn_rotated_tilted:shape_drawn_rotated_tilted \
    zoom_draw:zoom_draw zoom_draw_zoomed:zoom_draw_zoomed layers:layers_hidden layer_order:layer_order \
    merge:merge cut_paste:cut_paste paper_colour:paper_colour image:image image_no_move:image_no_move \
    paper_texture:paper_texture; do
    art=${pair%%:*}
    png=${pair##*:}
    [ -f "samples/$art.art" ] && [ -f "samples/$png.png" ] || continue
    size=$(sips -g pixelWidth -g pixelHeight "samples/$png.png" 2>/dev/null | awk '/pixelWidth/{w=$2} /pixelHeight/{h=$2} END{print w "x" h}')
    "$APP" --export "samples/$art.art" "target/gpu-export/$png.png" "$size" >/dev/null 2>&1
    printf '%-28s ' "$png"
    ./target/release/examples/png-compare "target/gpu-export/$png.png" "samples/$png.png" "target/gpu-export/$png-diff.png"
done
