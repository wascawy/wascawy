# Kurrawong app

Qt 6 / QML app with a GPU renderer for Mischief documents: open, draw,
undo and save `.art` files.

- Drawing: pen (tablet events at the window; on macOS a native fallback
  when Qt delivers the pen as a mouse) or left mouse button. Marker,
  pencil, chisel and eraser; size, opacity and colour in the toolbar.
  Strokes are recorded like Mischief's (view coordinates + pen transform,
  curve-fit smoothing, 1/32-unit steps) by `crates/engine/src/editor.rs`.
- Pan: middle button, Space + drag, or two-finger scroll. Zoom: pinch or
  Cmd/Ctrl + scroll.
- Saving: Save As writes an `.art` file (via a temporary file, so a failed
  save can't damage an existing drawing). Opened files are never
  overwritten until you choose Save As.

Checked 2026-12-02 on macOS: drawing with Apple Pencil via Sidecar and
with the trackpad works, and Mischief 2.1.5 opens files drawn and saved in
Kurrawong and shows them correctly.

- `scenerenderer.*`: draws a scene (built by `crates/engine/src/gpu.rs`)
  with QRhi: one texture per layer, operations in action-log order, then
  the layers composited over the paper colour.
- `shaders/`: Mischief's brush formulas (marker, chisel, pencil), plus
  clear and copy shaders. Marker and chisel strokes keep only their
  densest fragment per pixel (two passes: depth-only max, then colour with
  depth EQUAL and a per-stroke stencil reference), matching the CPU
  reference renderer.
- `doccanvas.*`: the canvas item and input; `macpen.*`: macOS pen
  fallback; `crates/ffi` is the Rust bridge (`cxx`, built by Corrosion).

## Build and run

```sh
cmake -S apps/kurrawong -B target/kurrawong-build -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_PREFIX_PATH=/opt/homebrew/opt/qt
cmake --build target/kurrawong-build -j 8
open target/kurrawong-build/kurrawong.app --args /path/to/drawing.art
```

Shortcuts: Cmd+N/O/S, Shift+Cmd+S, Cmd+Z, E toggles the eraser.

## Checking against Mischief

```sh
target/kurrawong-build/kurrawong.app/Contents/MacOS/kurrawong --export in.art out.png 1920x1320
apps/kurrawong/compare-samples.sh   # every sample in samples/
```

`--export` renders the document's saved view headlessly. On macOS (Metal),
2026-12-02: all samples match Mischief's exports as closely as the CPU
reference does (brushes 51.6 dB, shapes 80.3 dB, layers, merge, cut/paste,
zoomed and rotated views 46–78 dB). Not drawn yet: placed images and paper
textures.
