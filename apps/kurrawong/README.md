# Kurrawong app

Qt 6 / QML app with a GPU renderer for Mischief documents. For now it's a
viewer: open an `.art` file, pan and zoom.

- `scenerenderer.*`: draws a scene (built by `crates/engine/src/gpu.rs`)
  with QRhi: one texture per layer, operations in action-log order, then
  the layers composited over the paper colour.
- `shaders/`: Mischief's brush formulas (marker, chisel, pencil), plus
  clear and copy shaders. Marker and chisel strokes keep only their
  densest fragment per pixel (two passes: depth-only max, then colour with
  depth EQUAL and a per-stroke stencil reference), matching the CPU
  reference renderer.
- `doccanvas.*`: the canvas item; `crates/ffi` is the Rust bridge (`cxx`,
  built by Corrosion).

## Build and run

```sh
cmake -S apps/kurrawong -B target/kurrawong-build -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_PREFIX_PATH=/opt/homebrew/opt/qt
cmake --build target/kurrawong-build -j 8
open target/kurrawong-build/kurrawong.app --args /path/to/drawing.art
```

Drag or two-finger scroll to pan; pinch or Cmd-scroll to zoom.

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
