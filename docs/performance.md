# Performance

## Measuring

```
cargo run --release -p wascawy-engine --example art-stress -- gen samples/stress/stress_5000.art 5000
cargo run --release -p wascawy-engine --example art-stress -- bench samples/stress/stress_5000.art
target/wascawy-build/wascawy.app/Contents/MacOS/wascawy --benchmark samples/stress/stress_5000.art 2880x1800 30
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
still scaled with the whole document (see fix 3).

How it works:
- The editor replays only new actions and appends their geometry
  (`Replayer`, `gpu::add_op`); undo truncates the scene. `take_sync`
  reports the unchanged prefix, so the renderer uploads only new vertices
  into growable buffers, straight from the editor (no scene copy).
- The renderer keeps each layer's texture between frames and draws only
  new ops while the view is unchanged; the live stroke is drawn on a copy
  of its layer. A checkpoint copy of the layers, 64–128 ops behind, lets
  undo restore and redraw a few dozen ops instead of everything.

## After fix 3 (2026-12-02)

Panning the whole drawing in view, at 2880 × 1800:

| Strokes | Full redraw per frame | Zoomed in 4×, full redraw | Spread over frames | Up to date after stopping |
|--------:|----------------------:|--------------------------:|-------------------:|--------------------------:|
|   1,000 |   5 ms |  2 ms | 4.5 ms (always up to date) | — |
|   5,000 |  21 ms |  7 ms | 5.2 ms | 14 ms (3 frames) |
|  20,000 |  80 ms | 28 ms | 5.8 ms | 135 ms (24 frames) |
|  50,000 | 218 ms | 71 ms | 6.4 ms | 304 ms (49 frames) |

The canvas uses the spread-over-frames path: after a view change, a redraw
that doesn't fit in one frame's budget is drawn a chunk per frame into a
second set of layer textures, while the last complete image is shown
moved (scaled, rotated) to the new view. When the redraw completes it
replaces the shown image; small drawings redraw fully every frame as
before. `--benchmark` checks the settled image and a zoomed-in view
against drawing everything without culling (identical).

How it works:
- Each stroke carries its bounds (`DrawStroke::bounds`); ops that can't
  touch the output aren't drawn. This is a linear scan, which is cheap at
  these sizes (no spatial index yet).
- The budget (`SceneRenderer::setFrameBudget`, 3 M in the canvas) counts
  vertices drawn, so it tracks vertex cost but not fill cost; zoomed in,
  strokes cover more pixels per vertex.
- Drawing while a redraw is in progress used to finish it at once; it
  no longer does (see "Pen down during a redraw" below).
- Memory: while navigating, a second set of layer textures exists
  (about 20 MB per layer at Retina size); it's freed when the view
  settles.
- The pencil's grain is hashed from screen position (as in Mischief), so
  it changes when the view moves; the moved preview keeps the old grain
  until the redraw lands.

Zoomed in, culling cuts the full redraw by about 3× rather than 16×,
because the remaining cost is fill (each visible stroke covers 16× more
pixels).

## After fix 4 (2026-12-03)

Peak memory of `--benchmark` (whole process, `/usr/bin/time -l`) and the
first frame, at 2880 × 1800:

| Strokes | Geometry before | Geometry after | Peak memory before | Peak memory after | First frame before | First frame after |
|--------:|----------------:|---------------:|-------------------:|------------------:|-------------------:|------------------:|
|   1,000 |    ~70 MB |   3.4 MB |       — | 0.45 GB |   34 ms |  25 ms |
|   5,000 |   ~370 MB |    19 MB |       — | 0.71 GB |  124 ms |  49 ms |
|  20,000 |   ~1.4 GB |    74 MB |       — | 1.24 GB |  447 ms | 135 ms |
|  50,000 |   ~3.5 GB |   178 MB | 23.6 GB | 2.43 GB | 1682 ms | 302 ms |

Redraw times are unchanged (the cost is fill, not vertices). Opening
still takes about 2 s at 50,000 strokes: that is curve fitting and
replay, not geometry.

How it works:
- The buffers hold only points (marker, chisel: x, y, pressure) and
  pencil stamps (x, y, pressure, radius), 12–16 bytes each instead of
  six vertices of 32–80 bytes per segment.
- Strokes are drawn instanced, six vertices per instance. Marker and
  chisel bind the points buffer twice, one point apart, so instance `i`
  sees the segment from point `i` to `i + 1`; each op's buffer offset
  selects its first point, so no base-instance support is needed. The
  vertex shaders build the same quads the CPU used to (the chisel nib
  length uses the scale the scene was built at, `nib_scale`).
- Cached vs full redraw can now differ by one level in a rare pixel
  (`--benchmark` allows 1). Each stroke keeps its densest fragment by
  writing `band + density × ε` to a 32-bit float depth buffer; at high
  band numbers densities within about 6·10⁻⁵ tie, and culling changes
  which band a stroke gets, so a tie can resolve to the other fragment.

## Opening (2026-12-03)

At 50,000 strokes, opening took about 2.0 s on the UI thread:

| Stage | Before | After |
|---|---:|---:|
| Decompress (41 MB body) | 1650 ms | 1500 ms |
| Parse body | 26 ms | 26 ms |
| Replay (twice: scene and undo state) | 47 ms | 47 ms |
| Stroke geometry (fit, stamps, bounds) | 272 ms | 94 ms |

- Decompression dominates and can't go much faster: `.art` bodies are
  one LZMA stream, which decodes serially. liblzma takes 1.34 s on the
  same stream (31 MB/s); ours is now about 27 MB/s (literal contexts in
  one table, as in the LZMA SDK). Recompressing the stress file with
  real match finding (23.6 MB instead of 32 MB) still takes 1.35 s to
  decode. `cargo run --release -p art-format --example art-time -- FILE`
  times the stages.
- Stroke geometry is built on all cores (each stroke's is independent),
  then appended in log order into buffers reserved once.
- The app opens files on a worker thread and swaps the document in when
  it's ready ("Opening …" in the status bar meanwhile), so the window
  stays responsive. Only the latest open counts.

## Plan

1. Incremental scene. Done.
2. Keep the rendered layers between frames. Done.
3. Navigation: cull strokes outside the view and spread redraws over
   frames, showing the cached image moved meanwhile. Done. Not done:
   a spatial index, and simplifying strokes under a pixel when zoomed
   out.
4. Memory: generate the expanded geometry on the GPU from the points
   instead of expanding strokes into quads on the CPU. Done.
5. Opening: geometry on all cores, open off the UI thread. Done.
6. Layer thumbnails are drawn by the CPU reference renderer on a worker
   thread, 300 ms after editing pauses, only for layers that changed. The
   UI thread spends 2 ms (signatures) plus 10 ms (document copy) at
   50,000 strokes. Marker and chisel points closer than half a pixel are
   merged first (`RenderOptions::simplify_px`; pencil keeps every stamp,
   as its tone builds up from them): the worker takes 43 ms at 5,000
   strokes and 0.43 s at 50,000 instead of 0.15 s and 1.6 s, and every
   thumbnail stays within 40 dB of the exact one. Not done: drawing only
   new strokes onto the previous thumbnail; simplifying on the GPU canvas
   when zoomed out.
   Decompression (~30 ms per MB of body) remains.

## Pen down during a redraw; frame-time budget (2026-12-05)

On the user's Linux tablet (Intel GPU, OpenGL in a Fedora distrobox), at
1920 × 1200 and 5,000 strokes, a full redraw took about 500 ms, so
putting the pen down soon after panning stalled for a second or more, and
the fixed 3 M budget made each spread-out frame slow too.

- Pen down: the live stroke no longer waits for the redraw. Its layer's
  shown image (the last complete redraw, or this one if it just
  completed) is drawn moved to the current view into the live stroke's
  copy of the layer, and the stroke is drawn on that, so the eraser works
  too. When the redraw completes, the next frame uses it as usual. The
  checkpoint is only taken once every document op is drawn.
  `--benchmark` reports it as "pen down during it + frame": at 50,000
  strokes on the M1 Max, 5.6 ms instead of about 200 ms. Test:
  `liveStrokeDuringARedrawDoesntWait` (brush and eraser).
- Budget: the canvas sizes each spread-out frame by the time between
  frames (`SceneRenderer::adaptFrameBudget`): above 24 ms it shrinks in
  proportion, below 18 ms it grows by 1/8, between 20,000 and 3 M
  (the old fixed value, so fast GPUs behave as before). The time between
  frames includes waiting for the GPU once it falls behind, which is
  what makes this work without GPU timestamps.
- Not checked: whether the tablet's GPU is actually in use (the user
  didn't want to chase it). 500 ms per full redraw is about 50× slower
  per pixel than the M1 Max, which suggests software rendering
  (`llvmpipe`, e.g. `mesa-dri-drivers` missing in the distrobox).
  `--benchmark` now prints the GPU's name.

## Adaptively sampled distance fields

Mischief rendered with ADFs (Frisken and Perry, MERL). Wascawy doesn't
use them: its renderer reproduces Mischief's output from the action log
with ordinary GPU rasterisation, and resolution independence comes from
re-rasterising at the current view. The plan above uses only standard
techniques (incremental drawing, caching, culling, level of detail).

## Layer textures only where needed (2026-12-03)

The GPU renderer keeps each layer as a window-sized texture, plus a
checkpoint copy and, while a redraw is spread over frames, a second set.
Hidden sketch layers (one per paste, so one per moved selection) are never
drawn on directly: pastes draw their content into the destination layer.
Textures are now made only for layers that are shown or that some op draws
on or merges from. Six selection moves: 7 layers, 1 texture (about 20 MB
each at 2800×1800 saved per sketch layer, times up to three copies).
