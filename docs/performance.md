# Performance

## Measuring

```
cargo run --release -p kurrawong-engine --example art-stress -- gen samples/stress/stress_5000.art 5000
cargo run --release -p kurrawong-engine --example art-stress -- bench samples/stress/stress_5000.art
target/kurrawong-build/kurrawong.app/Contents/MacOS/kurrawong --benchmark samples/stress/stress_5000.art 2880x1800 30
```

`--benchmark` drives the editor the way the canvas does (same sync code)
and exits with an error if the cached image differs from a full redraw.

`gen` writes random scribbles (marker, pencil, chisel; 20–300 points each,
about 160 points per stroke on average) over a 6000 × 4000 area, with a
saved view showing all of it. `bench` times editor operations; `--benchmark`
times GPU upload and full redraws while panning (headless, Metal).

## Baseline (2026-12-02, Apple Silicon, 2880 × 1800 output)

| Strokes | Vertices | Open | Stroke end (rebuild) | Undo | Scene copy | Upload + first frame | Redraw (median / worst) |
|--------:|---------:|-----:|---------------------:|-----:|-----------:|---------------------:|------------------------:|
|   1,000 |   1.4 M  |   49 ms |  14 ms |  15 ms |   7 ms |   34 ms |   4 / 16 ms |
|   5,000 |   7.7 M  |  246 ms |  77 ms |  77 ms |  49 ms |  124 ms |  18 / 53 ms |
|  20,000 |  30.4 M  |  987 ms | 389 ms | 314 ms | 210 ms |  447 ms |  70 / 217 ms |
|  50,000 |  73.6 M  | 2444 ms | 969 ms | 769 ms | 527 ms | 1059 ms | 176 / 807 ms |

The live stroke itself is cheap at every size (about 0.04 ms per pen
sample for a 300-sample stroke).

What the numbers mean in use: everything scales with the whole document.
At 5,000 strokes the end of each stroke stalls for roughly a quarter of a
second (rebuild + copy + upload), and panning or drawing redraws at about
50 fps; at 20,000 strokes it's under 15 fps.

## After fixes 1 and 2 (2026-12-02)

| Strokes | Frame, nothing changed | Frame while drawing | End stroke + frame | Undo + frame | Panning (full redraw) |
|--------:|-----------------------:|--------------------:|-------------------:|-------------:|----------------------:|
|   1,000 | 0.4 ms | 0.5 ms | 0.4 ms | 0.8 ms |   5 ms |
|   5,000 | 0.4 ms | 0.5 ms | 0.4 ms | 0.8 ms |  20 ms |
|  20,000 | 0.6 ms | 0.6 ms | 0.7 ms | 0.9 ms |  78 ms |
|  50,000 | 0.5 ms | 0.6 ms | 1.1 ms | 1.8 ms | 199 ms |

Drawing and undo no longer depend on document size. The cached image is
identical to a full redraw (checked by `--benchmark`). Opening and panning
still scale with the whole document (fix 3 and later work).

How it works:
- The editor replays only new actions and appends their geometry
  (`Replayer`, `gpu::add_op`); undo truncates the scene. `take_sync`
  reports the unchanged prefix, so the renderer uploads only new vertices
  into growable buffers, straight from the editor (no scene copy).
- The renderer keeps each layer's texture between frames and draws only
  new ops while the view is unchanged; the live stroke is drawn on a copy
  of its layer. A checkpoint copy of the layers, 64–128 ops behind, lets
  undo restore and redraw a few dozen ops instead of everything.

## Plan

1. Incremental scene. Done.
2. Keep the rendered layers between frames. Done.
3. Navigation: cull strokes outside the view (bounding boxes in a spatial
   grid), skip or simplify strokes under a pixel when zoomed out, and while
   a pan/zoom gesture is in progress show the cached image transformed,
   catching up with full detail progressively.
4. Memory: vertex data is large (a stroke's points are expanded on the
   CPU, ~9 vertices per point; 50,000 strokes ≈ 3.5 GB). Generate
   expanded geometry on the GPU from the points instead.

## Adaptively sampled distance fields

Mischief rendered with ADFs (Frisken and Perry, MERL). Kurrawong doesn't
use them: its renderer reproduces Mischief's output from the action log
with ordinary GPU rasterisation, and resolution independence comes from
re-rasterising at the current view. The plan above uses only standard
techniques (incremental drawing, caching, culling, level of detail).
