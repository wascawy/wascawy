# Mischief reverse-engineering notes

Target: Mischief 2.1.5 (`com.madewithmischief.mischief`), x86_64 Mach-O.
Tools: `nm`/`c++filt` for symbols; Ghidra 12.2 via REA for decompiling.

These notes describe **behavior in our own words** so it can be
reimplemented. Don't paste decompiled code or Mischief's shader source into
this repo.

Labels: **observed** = read directly from code or strings;
**inferred** = our interpretation; **unknown** = not yet checked.

## Binary overview

- 7,691 functions (Ghidra), ~5,400 after removing bundled libraries. Symbols
  are not stripped, so names are meaningful.
- Bundled libraries: LZMA SDK, libcurl, OpenSSL, libjpeg, lodepng, FreeType.
- Qt 4.8 (QtCore, QtGui, QtNetwork) for the UI; Cocoa/ObjC for the app shell,
  window and gestures; legacy OpenGL with GLSL 1.20 for drawing.

### Subsystems by symbol prefix

| Area | Symbols | Notes |
|---|---|---|
| Drawing engine (C) | `gfx*` (141), `Render*`, `Make*CellVertices`, `*Vexel*`, `CurveFitPointList` | Canvas, layers, ops, VBOs, undo/redo, PNG/JPEG I/O, transforms. Source file named `gfxSketchRender.c` in shader comments |
| File format | `ReadCanvasFromByteStream`, `ReadOpFromByteStream`, `WriteLayerOpToByteStream`, `PackPointIntoByteStream`, `gfxCompress/DecompressByteStream` | |
| App commands (C) | `app*` (195), `appProcess*` | One function per user command: undo, layers, pins, tools, pen settings, export |
| UI (C++, Qt) | `GUI*` classes (~60), `GUIManager`, panels and controllers | Brush/color/layer/navigation/paper panels |
| Presets | `BrushPresets`, `BrushPresetsIO`, `ColorPresets`, `ColorPresetsIO` | |
| Pins | `PinSystem`, `Pin`, `pin*`, `GUIPin*` | Saved named views |
| Input | `WacomTouchDevice`, `MultiTouchMgr`, `GestureInterpreter`, `TwoFingerFreeXformGes`, `appGestureRecognizer` (ObjC) | |
| Paper | `GetPaperTexture`, `RenderCanvasPaper`, `GUIPaper*` | Textures in `Resources/Paper` |
| Licensing/web | `Licensing`, `lic*`, `WebAPIInterface`, `Community`, `Analytics`, `SoftwareUpdate` | Not needed |
| Editions | `AppVersionFree`, `AppVersionPaid`, `AppVersionSprout` | |

## File compression (observed)

`.art` bodies are **standard LZMA1** (lc=3, lp=0, pb=2) via the LZMA SDK
(`LzmaCompress`/`LzmaUncompress`, used by `gfxCompressByteStream` and
`gfxDecompressByteStream`). Python's `lzma` decodes the sample with a
synthetic header. See `art-format.md`.

## Brush size curve (observed)

`BrushSizeCurve` maps the size slider `x` in 0..1 to a width:

| x | width |
|---|---|
| < 1e-8 | 0 |
| [1e-8, 0.05) | 1 |
| (0.05, 0.08) | 2 |
| otherwise | 2^(6x + 1), so 2..128 |

`InverseBrushSizeCurve` is approximately
`(log2(0.984375·w + 2) − 1) / 6`. It is not an exact inverse of the
above (the 0.984375 = 63/64 factor). `ZoomPenWidth` clamps
the pen width to 2..128.

## Rendering model

### Overall (observed + inferred)

Mischief is a **GPU vector renderer**, not a pixel painter. Each operation
(stroke, shape, image) is turned into triangles in per-layer vertex buffers
(`gfxAddDrawingOpToLayerVBO`), and every frame redraws them
through pen shaders. Cell geometry depends on the zoom scale, so strokes
stay sharp at any zoom (inferred: geometry is rebuilt when zoom changes
enough; unknown: the exact trigger).

### Stroke centerline (observed)

`GetVexelFromPointList` turns consecutive recorded points
into **cubic Bézier segments** ("vexels") of (x, y, pressure):

- Segments shorter than 11 units are straight (control points = endpoints).
- Otherwise handles are ⅓ of the segment length along a tangent estimated
  from neighboring points; pressure handles move by ⅙ of the pressure
  change.
- If the turn into the next segment has direction dot product < 0.2, the
  point is a corner and isn't smoothed.

`gfxTessellatePointList` / `TessellateVexel` flatten the curves with a
tolerance of `max(0.25 / scale, 0.0002)` where `scale` is the current
zoom scale (observed in `MakeCellVertices`).

### Input smoothing: `CurveFitPointList` (observed)

`CurveFitPointList` rewrites a stroke's point list in place.
It is called from `gfxUpdateDrawing` (while drawing) and
`gfxFinalizeDrawing` (at pen-up), so it shapes what is stored in the file.

1. Walks the points building the Bézier segments above. A segment ends a
   "run" when it is the last one, shorter than 11 units, or followed by a
   corner (or a short segment).
2. Each segment is flattened back into points: normally with
   `TessellateVexel` at tolerance 0.25; in mode 4 (a context setting at
   `+0x70`, meaning unknown) by sampling at `min(10, round(length))` even
   steps with linear pressure.
3. Each run (≥ 3 points) then gets N in-place smoothing passes over x, y
   and pressure: `v[j] = 0.2·(v[j−1] + v[j+1]) + 0.6·v[j]` with `v[j−1]`
   already updated, endpoints fixed, pressure clamped to 0..1 (mode 4: plain
   neighbor average). N is the third argument, inferred to be the user's
   "curve-fit level" (`appProcessSetCFitLevel`).

An earlier reading (runs break at every segment shorter than 11 units, so
slow strokes get no smoothing) is **contradicted by data**: Mischief's
stored strokes are 2–5× smoother than raw Sidecar input (median turn per
sample 1.2–3.2° vs 5.5–14°; sideways deviation relative to step length
0.014–0.05 vs 0.07–0.15). Applying 2–4 of the passes above to raw input
reproduces Mischief's level on slow strokes, moving points < 1 pt. So
slow strokes are smoothed; how exactly the runs work needs a closer read.
Unknown: what `gfxUpdateDrawing` does to raw input first.

### Sidecar input (observed, pen-input test app log)

- About 130 samples per second; slow strokes step 1.3–1.8 pt, a fast one
  up to 17.6 pt.
- Positions are fractional; ~18% of samples repeat the previous position.
- The first sample of every stroke has pressure 20/255 (0.0784), the same
  value found at the start of every Mischief stroke, so it comes from
  macOS/Sidecar, not Mischief.
- Mischief's canvas units look about twice our logical points (its steps
  average 2.6 units vs our 1.3–1.8 pt): inferred to be backing pixels.

### Pen types (observed in `SetOpenGLPenShader`, `MakeCellVertices`)

| `kind` | Shader | Cells |
|---|---|---|
| 0 | marker | Line cells along the stroke plus square corner cells (`MakeMarkerCellVertices`, not yet read) |
| 1 | pencil | Axis-aligned square stamps along the centerline |
| 2 | marker | Chisel/calligraphy nib on a fixed 45° diagonal (see "Chisel pen") |

### Pressure parameters (observed)

The shader uniforms come from the pen settings:

- `maxPenWidth = scale × canvasZoomFactor × size`
- `widthMinToMaxRatio = 1 − size_min`
- `opacityMinToMaxRatio = 1 − opacity_min`
- `noiseScale = noise` (pencil only)

So the file's `size_min` / `opacity_min` are **pressure sensitivity
amounts** (0 = no effect, 1 = fades to zero at no pressure), not minimums.
At pressure `p` both shaders use `width = maxPenWidth × (ratio·(1−p) + p)`
and likewise for opacity.

### Chisel pen (observed, confirmed against an export)

Pen kind 2 (`MakeCellVertices`) sweeps a flat nib along the stroke:

- The nib is a segment through each point along the fixed diagonal
  `(√½, √½)`, half-length `3·r` where `r` is the pen radius at that
  pressure (`size/2 × response`).
- Thin pens: for `r` < 0.8 px the half-length becomes `5r − 1.6`, and for
  `r` ≤ 0.32 px it is 0 (a dot).
- Cells cover the quad swept between consecutive nibs, shaded by the
  marker shader: coverage is the marker edge profile at radius `r` around
  that swept shape, with the per-stroke self-overlap rule.

Rendering it this way brings the chisel stroke in `testdata/brushes.art` to
43 dB; the remaining differences are isolated pixels along cell seams.

### Pencil shader (observed, paraphrased)

Per fragment in a stamped square, with `d` = distance from the stamp
center normalized to the pen radius:

1. Noise: a per-pixel pseudo-random value in [−0.5, 0.5] × `noiseScale`,
   seeded from the screen position scaled by `d` (the common
   `fract(sin(dot(v, (12.9898, 78.233))) × 43758.5453)` hash). Its strength
   is full in the middle and fades linearly to zero over the outer quarter
   (`clamp(4(1 − d), 0, 1)`).
2. Opacity ramp: `clamp(0.95 − d + noise, 0, 1)`, times the pressure opacity.
3. Stamp-artifact correction: if the vertex alpha ≥ 0.3 and opacity ≤ 0.5,
   square it relative to 0.5 (`o·o/0.5`); else if opacity ≤ 0.35, the same
   relative to 0.35.
4. Output premultiplied: `color × opacity`.

Stamp spacing (`MakeCellVertices`): step = `max(0.2 × size × zoom, 0.1)`
scaled by the pressure width factor (at least 0.1); position and pressure
are interpolated linearly between points.

### Marker shader (observed, paraphrased)

- Edge anti-aliasing: a 1.6-pixel ramp centered on the edge,
  `clamp((radius − dist + min(0.8, radius)) / 1.6, 0, 1)`, so thin strokes
  fade out instead of vanishing.
- Output premultiplied: `color × opacity × profile`.
- **Self-overlap:** each stroke is drawn into its own depth band (band size
  2⁻¹⁵ = `VBO_Z_BAND_INCREMENT`) and writes depth `zOffset + density ×
  band`. With a depth test, overlapping parts of one stroke keep the
  denser fragment instead of blending twice. Inferred: depth test is
  `GREATER` or similar; unknown: confirm in `RenderDrawingOperation`.

### Blending (observed, `SetOpenGLColorAndBlendState`)

- Pen: vertex color premultiplied by alpha; blend `ADD` with
  `(ONE, ONE_MINUS_SRC_ALPHA)` (premultiplied "over").
- Eraser: color 0; `(ZERO, ONE_MINUS_SRC_ALPHA)`, which scales existing
  coverage down by the eraser's density.
- Shader comments mention compositing with an "under" operator in
  `gfxSketchRender.c`; unknown: where (likely layer compositing).

### Shapes (observed, `MakeCellVertices`)

Shapes are built as point lists with pressure 1.0 and drawn by the pen:

- Line (`0x02`) and polylines (`0x03`, `0x04`): points as stored.
- Rectangle (`0x05`): fields are center x, y and width, height; a closed
  5-point outline.
- Ellipse (`0x06`): 120 points, one every 3°, center `(a, b)`, radii
  `(c/2, d/2)`. **This contradicts** the Python reference's conversion
  (`cx + rx/4`); confirmed against an export. The fifth field (angle)
  isn't used here; it turns the outline elsewhere (see "Editable shapes"
  below).

### Editable shapes (observed)

A rectangle or ellipse isn't finished when the pen lifts: it stays
editable, with its centre, size and angle held by the app, and every
change rewrites the same action (the log records only the final shape,
one undo step). Lines, polylines and polygons are finished at once. An
imported image being placed goes through the same code, then the tool
returns to the one before.

- Hovering picks what a press does, measured along the shape's own
  (rotated) axes from its edges: within 5 px of a corner, **scale**
  about the centre (the size becomes twice the pointer's offset along
  each axis; with Shift, the proportions at the press are kept); inside,
  **move**; within 15 px outside a corner, **rotate** by the angle swept
  about the centre; anywhere else, **commit**. The committing press
  doesn't start a new shape. The cursor changes to match.
- Escape commits (it doesn't cancel), as do choosing a tool or shape
  and starting anything else. Undo commits, then undoes, so the shape
  goes. Changing the pen colour or brush doesn't commit, but the shape
  keeps the pen it was drawn with.
- The angle is stored in degrees, counter-clockwise with y up, about the
  centre (`shape_angle`: a square turned −29°, 88.8 dB). Images store
  theirs the same way; whether it's drawn for them isn't known.

Wascawy: rectangles and ellipses stay editable with the selection's
handles (its grab sizes, not Mischief's), keep the view they were drawn
in if the view changes, and are committed before a pen change, a layer
command, saving or exporting (so the pen can't change under them).

## Rendering check against Mischief's export (observed)

`crates/engine` replays `testdata/brushes.art` with a CPU renderer built
from the formulas in these notes and compares it with Mischief's PNG export
(`examples/art-compare.rs`). Overall PSNR 51.5 dB, no pixels off by more
than 64 levels. Per brush: markers and plain erasers 46–57 dB, pencils
46–48 dB (noise differences within ±15 levels), chisel 43 dB. This
confirms:

- Pen `size` is the stroke width in canvas units at full pressure, and at
  zoom 1 canvas units are export pixels (canvas zoom factor 1).
- Width and opacity respond **linearly** to pressure as in the shaders
  (`ratio·(1 − p) + p`, `ratio = 1 − size_min`).
- The marker's edge filter, the pencil's stamps/noise/correction, the
  eraser's blend and premultiplied 8-bit vertex color are as described.
- Stroke pressure bits were misread by earlier parsers (see
  `art-format.md`); with that fixed, everything above lines up.

**Shapes** (`testdata/shapes.art`): 81.4 dB, max difference 1 level, so
effectively pixel-identical. Confirms: shapes are point lists at pressure
1.0 drawn with the current pen, without curve fitting; rectangles are
centre + size; ellipses are 120 points with radii width/2, height/2;
polyline `0x03` is open and `0x04` closed; joins are round.

**Views** (`testdata/brushes_zoom_pan.art`, 50.1 dB): an export renders the
current view. Output pixel (y up) = view matrix × layer matrix × layer
point, with brush widths scaled by the same factor. Both matrices are in
the document header. Layer-transform actions (`0x0d`) are undo history:
the header already holds each layer's final matrix, which is not simply
the product of the logged transforms.

**Strokes drawn while zoomed** (`zoom_draw`, 60.5 dB; `zoom_draw_zoomed`,
55.4 dB): stroke points are recorded in the coordinates of the view they
were drawn in. The preceding pen transform (`0x33`) maps them into the
layer, and its zoom scales the brush: pen size is fixed on screen, so a
stroke drawn zoomed in 2.4× is 1/2.4 as wide on the canvas.

**Layers** (`layers`, 63.6 dB; `layer_order`, 68.7 dB): layer opacity
and visibility from the header; the display-order list is bottom first.

**Merge down** (`merge`, 68.2 dB): action `0x0c` on the target layer
composites layer `from` (scaled by `opacity_src`, the merged layer's
opacity) over the target (scaled by `opacity_dst`). The merged layer stays
in the layer list but leaves the display order.

**Cut, copy and paste** (`cut_paste`, 46.1 dB):

- Cut (`0x0e`) clears a rectangle `[x, y, w, h]` (y up) from its layer.
- Cutting or copying stores whole copies of the affected strokes in a
  hidden "Sketch Layer". Their actions live in a section after the action
  list (see `art-format.md`).
- Paste (`0x0f`) on a new layer draws the sketch layer's strokes clipped
  to the rectangle, placed by the paste's second matrix and then by the
  layer's header matrix. The first matrix and both zooms were identity / 1
  in the sample. See "Selections" below for the frames.
- Only whole-layer and whole-canvas rotation exist in the UI; a rotated
  canvas is a rotation in the view matrix (`shapes_rotated`, 79.3 dB).

**Shapes drawn on a rotated canvas** (`shape_drawn_rotated`, 69.3 dB;
`shape_drawn_rotated_tilted`, 69.2 dB; same log, two views): shapes are
recorded like strokes, in the coordinates of the view they were drawn in,
and placed by the pen transform (here a 31° rotation). Their angle field
stays 0: it only changes when a shape is turned while still editable.

**Paper colour** (`paper_colour`, 53.3 dB): the background is the paper
colour as plain RGB (`RenderCanvasPaper` fills a quad with `glColor3ubv`).
The float after it in the header is not alpha: it was 0.474 with no
texture and the export was opaque. Inferred: it is the paper texture
strength.

**Paper texture** (`paper_texture`, 49.6 dB): the texture is embedded in
the file as `images[0]` (a 2048×2048 JPEG) and header field `0x08`
becomes 1. `gfxRenderPaper` draws it, confirmed by
`examples/paper-probe.rs` (bare paper within 0.66/255 on average):

- texture coordinates are output pixels divided by the texture size (GL
  convention: pixel centres, y up), rows flipped, wrapping, trilinear
  (mipmapped) filtering, tinted by the paper colour (`GL_MODULATE`);
- a base pass at 1.5× scale, then extra passes blended with constant
  alpha in an octave scheme driven by `z = 1.25 × paper zoom`: for
  z ≥ 1 a 3× pass at α `(z − 1)/2`, and 6×, 12×… passes as z doubles; for
  z < 1 the same with 0.5×, 0.4/f… on `1/z`. At zoom 1 that is the 3×
  pass at α 0.125;
- a final full-screen pass blended with constant alpha `1 − strength`;
  it has no texture coordinates, so (inferred) it samples one texel.

Unknown: the paper zoom and transform for zoomed or panned views (the
texture matrix is multiplied by a paper matrix and `ApplyPaperActiveXform`;
neither is in the file as far as known). The renderer draws the paper as
at zoom 1, fixed to the output. A zoomed or panned paper sample would
show how the paper follows the view.

**Placed images** (`image_no_move`, 46.4 dB; `image`, 37.4 dB): imported
images are embedded in the file (type 0 = JPEG, 5 = PNG) and each import
creates its own layer. Action `0x07` places image `image_id` as a
rectangle by centre and size in that layer, through the pen transform.

- The rectangle's bottom-left corner is snapped down to whole units
  (`floor`); size is kept. At 1:1 every sample then lands on a texel
  centre, so the export is pixel-exact (verified: image pixel (i, j) at
  export pixel (682 + i, 395 + j) with zero difference).
- Sampling is bilinear. Without the snap, half-unit corners (odd sizes
  centred on whole units) put samples between texels and blur the image;
  scaled images were then ~1 px off.
- Remaining differences in `image`: the shrunk, rotated photo shows fine
  grain differences (inferred: Mischief uses mipmaps when minifying).

**Delete, clear, merge down** (from `appProcessDeleteActiveLayer`,
`appProcessClearActiveLayer`, `appProcessMergeActiveLayerDown`,
`gfxDeleteLayer`, `gfxClearLayer`, `gfxMergeLayerDown`, `gfxSaveCanvas`):
- Delete removes the layer from the display order, decrements its
  reference count and records canvas history entry 9; the layer below
  becomes active. Deleting the only layer clears it instead.
- Clear records reversible layer op 10 (the layer's first-op index,
  matrix and zoom, 0x48 bytes), then sets the first-op index to the
  current op count and resets the layer matrix to identity. Clear and
  merge refuse a hidden layer ("…because it is not visible").
- Merge down records op `0x0c` on the layer below: from layer, the upper
  layer's opacity, the lower layer's opacity, a matrix and zoom from the
  canvas operation-to-layer transform. The upper layer leaves the
  display order and the lower one gets opacity 1.
- Saving writes no action for codes 9, 10, 11 or 16; it skips every
  action of a layer whose reference count is 0 (deleted) and actions
  before a layer's first-op index (cleared). Saved files are compacted.
- Wascawy keeps the action log append-only instead: delete only leaves
  the display order (as merged layers do) and clear appends a cut
  covering the whole layer.

**Selections** (`_gfxCopySelection`, `_gfxCutSelection`,
`_gfxPasteSelection`, the selection-transform functions, and
`_appProcessMouseDown`/`Motion`/`MouseUp` tool cases 0 and 15):

- The marquee (tool 0) is a rectangle in window coordinates: press sets a
  corner, drags set the size (Shift makes it square, keeping the signs),
  release normalises it to positive size.
- Copy needs a visible layer. It makes a layer on a separate sketch canvas
  with the source layer's matrix and zoom, copies the ops that touch the
  rectangle (`_RecursiveSelectionCopy`, through the canvas matrix, so the
  rectangle is in window coordinates), and remembers the rectangle, the
  canvas matrix and zoom. The previous sketch layer is destroyed. Copying
  an empty region fails ("…the selection region is empty").
- Cut is a copy, then reversible op `0x0e` with the rectangle on the
  layer. Cut, copy and paste first record the pen transform if it changed
  (`gfxUpdateOperationToLayerXform`), so the rectangle is in the view's
  coordinates like strokes (inferred: the sample's view is the identity).
- Paste (`_appProcessPasteSelection`) adds a layer (at most 20), then
  `_gfxPasteSelection` at ((window − copied size) / 2): centred. It copies
  the sketch layer into this canvas once (an index map remembers it, so
  pasting again reuses it; sketch layers are real layers, rendered with
  `_gfxMakeLayerVBO`), and records op `0x0f`: sketch layer, rectangle,
  matrix 1 = the canvas matrix when copied, zoom 1, matrix 2 = a
  translation by (paste point − rectangle corner), zoom 2 = 1. The tool
  then becomes 12, the layer move tool.
- So a paste draws the sketch layer's content through (sketch layer
  matrix, then matrix 1) into the window it was copied from, clips it to
  the rectangle there, and places it with matrix 2 and the pen transform.
  Wascawy draws it the same way: into a scratch layer, composited
  through the clip quad, so pastes of pastes, erasers and cuts inside a
  sketch behave as layers do.
- Transform selection (tool 15, `_gfxInitSelectionXform`): a cut, then a
  paste at the rectangle's own corner (matrix 2 identity) on the same
  layer. Dragging edits that paste op in place: matrix 2 =
  T(centre′)·R(angle°)·S(w′/w, h′/h)·T(−centre), zoom 2 = the mean scale
  (`_gfxFinalizeSelectionXform`). A press outside the box finishes; if
  matrix 2 is still the identity, both ops are undone.

**Saved view on open** (checked in Mischief 2026-12-05): `_ReadCanvasFromByteStream`
loads the view matrix (`+0x104`) and zoom (`+0x1c4`); opening keeps them,
shifted only if the window's viewport origin moved (`_gfxSetCanvasViewport`).
Wascawy-written files with rotated, zoomed or panned views reopen in
Mischief at that view (probe files with pastes plus rotation, zoom or
both). Reset Canvas View sets the identity matrix and zoom 1.

**Action `0x08`** is "add layer": it appears exactly when a layer is
created. The meaning of its argument is unknown.

Not yet matched: paper under zoomed/panned views, image minification (mipmaps?),
merges or pastes with non-identity matrices; image angles have never been
non-zero. Chisel strokes on a rotated canvas differ between Wascawy's
GPU and CPU renderers (about 20 dB); no Mischief sample shows which is
right.

## Image export (observed from a sample)

`testdata/brushes.png` (exported by Mischief at zoom 1, 1920×1320): pixel
coordinates equal file coordinates with y flipped (`png_y = 1320 − y`).
For example the stroke starting at file (1281, 1071) starts at PNG
(1281, 249). Usable as a reference image for rendering tests.

## Menus and shortcuts (observed)

Sources: `English.lproj/MainMenu.nib` (paid edition; decoded as a keyed
archive, `NSMenuItem` titles and key equivalents), the shortcut sheet
`hotkeys_ImagePaid.png` (shown by Help ▸ Shortcut Keys), and the dialog
nibs. Almost every item's action is `HandleMenuItem:` with tag 0, so the
code dispatches on the title. `MainMenuFree.nib` (free edition) lacks Save
Selection As, the selection items, Restore Defaults (except Restore All),
the Layers menu and two Window items, and adds Upgrade ▸ Buy Mischief.

Wascawy status: **done**; **wire** (the feature exists, it needs the
menu item or key); **small** / **large** (new feature); **skip** (Mischief
business or website). On Linux, Cmd is Ctrl, and the app menu's items
move: About to Help, Preferences to Edit, Quit to File.

| Menu | Item | Key | Wascawy |
|---|---|---|---|
| Mischief | About Mischief | | done (Linux: Help ▸ About) |
| | Preferences… | Cmd+K | done: cursor, smoothing, brush scaling with zoom (no usage data or splash screen: Wascawy has neither); Linux: Edit ▸ Preferences |
| | Hide / Hide Others / Show All | Cmd+H / Opt+Cmd+H | done by macOS |
| | Quit Mischief | Cmd+Q | done (Linux: File ▸ Quit, Ctrl+Q); offers to save unsaved changes, as do New and Open |
| File | New, Open…, Save | Cmd+N/O/S | done |
| | Open Recent ▸ (5 files) | | done (plus Clear Menu) |
| | Save As… | Shift+Cmd+S | done |
| | Save Selection As… | | done (hidden layers' parts kept too) |
| | Import Image… | Cmd+I | done: PNG/JPEG on a new layer, moved and scaled with the selection handles (no rotation) |
| | Export Image | Cmd+E | done: size dialog, PNG or JPEG; not yet Photoshop or one image per pin |
| Edit | Undo, Redo | Cmd+Z, Shift+Cmd+Z | done |
| | Clear Canvas | | done |
| | Reset Canvas View | Cmd+R | done: identity view, not the saved one (`_gfxResetCanvasXform`); Cmd+0 also works |
| | View All Strokes | Shift+Cmd+R | done (visible layers; see below) |
| | Flip Canvas Horizontally / Vertically | Cmd+F / Cmd+U | done |
| | Deselect, Cut, Copy, Paste | Cmd+D/X/C/V | done |
| | Transform Selection (sheet: Free Transform) | Cmd+T | done |
| | Restore Defaults ▸ Brushes, Paper, Layout, All | | done, except Paper (no paper settings yet; disabled). All keeps the palettes |
| Layers | New Layer | Shift+Cmd+N | done |
| | Delete Layer | | done |
| | Flip Layer Horizontally / Vertically | Shift+Cmd+F / Shift+Cmd+U | done |
| | Move Layer Up / Down | Cmd+] / Cmd+[ | done |
| | Merge Layer Down (sheet: Merge Layers) | Shift+Cmd+E (sheet only) | done |
| Window | Activate Window Opacity (toggle) | Cmd+W | done (QWindow opacity; starts at 0.7, a guess; Wayland ignores it) |
| | Increase / Decrease Window Opacity | > / < | done: 0.05 steps, 0.4 to 1, only while on |
| | Hide Interface | Tab | done |
| | Restore Layout | | done |
| | Color / Brush / Layer Panel, Toolbar | | done (kept between runs) |
| | Shape and Selection, Window Opacity, Undo/Redo | | skip: Wascawy's toolbar holds these tools |
| Help | Mischief Help…, Support Center…, Rate Us | Cmd+? | Wascawy Help (Cmd+?) opens the README; the rest skip |
| | Sample Files… | | skip for now |
| | Shortcut Keys | | done: Wascawy's own sheet |

Keys on the shortcut sheet but in no menu:

| Group | Keys | Wascawy |
|---|---|---|
| Brush | `[` or X smaller, `]` or C larger | done: ±1 px (Mischief clamps to 0–128, Wascawy to 1–200) |
| Brush | 1–9, 0: opacity 10–100% | done |
| Tools | Z zoom, R rotate, H pan | done |
| Tools | + / − zoom in / out | done |
| Tools | Space pan; B, E, I, U, M | done |
| Pins | P new pin, L next, J previous, Cmd+L last, Cmd+J first | done (L and J stop at the ends; whether Mischief wraps is unknown; glides to the pin where Mischief jumps) |
| Pins | A view all pins | done (no pin markers are drawn) |
| Continuous transforms | Space+drag pan | done |
| | Space+Cmd+drag zoom, Space+Shift+drag rotate (only the active layer when a layer tool is chosen) | done (Space+drag also moves the layer with a layer tool) |

Each item has its own handler, `_menu<Name>` (63 in the symbol table):
`_menuAboutSketch _menuCenterAndScale _menuClearCanvas _menuCopySelection
_menuCutSelection _menuDecreaseOpacity _menuDeleteLayer
_menuDeselectSelection _menuDisplayCanvasInfo _menuExit _menuExport
_menuFlipCanvasHorizontally _menuFlipCanvasVertically
_menuFlipLayerHorizontally _menuFlipLayerVertically _menuGUIBrushes
_menuGUIColour _menuGUIColourSwatches _menuGUIFrameGuides _menuGUILayers
_menuGUINavigation _menuGUIOpacity _menuGUIReset _menuGUIShape
_menuGUIUndoRedo _menuGlobalPenScale _menuHelpHelp _menuHelpRate
_menuHelpSupport _menuHelpSystemInfo _menuHelpTips _menuHelpWhatsNew
_menuHotkeys _menuImportImage _menuIncreaseOpacity _menuMergeLayerDown
_menuMoveLayerDown _menuMoveLayerUp _menuNewDocument _menuNewLayer
_menuOpenDocument _menuOpenRecent1..5 _menuPasteSelection _menuPreferences
_menuRedo _menuResetCanvasTransform _menuRestoreAll _menuRestoreLayout
_menuRestorePaper _menuRestorePens _menuSaveDocument _menuSaveDocumentAs
_menuSaveSelectionAs _menuToggleOpacity _menuToggleToolPanel
_menuToolbarLeft _menuToolbarRight _menuTransformSelection _menuUndo`.
Some aren't in the nib's menus (Canvas Info, Frame Guides, Colour
Swatches, Navigation, Tips, What's New, System Info, toolbar left/right),
so they're added at run time or unused.

- **Transform Selection** (`_menuTransformSelection` →
  `appProcessInitXformSelection`): with a selection, checks the active
  layer is visible ("…cannot be performed in the selected layer because
  it is not visible"), calls `gfxInitSelectionXform` ("…the selection
  region is empty" if nothing is in it), sets up the transform box from
  the selection rectangle, remembers the current tool and switches to the
  selection-transform tool (15). Without a selection it does nothing.
- **Clear Canvas** (`_menuClearCanvas` → `appProcessClearCanvas` →
  `gfxClearAllLayers`): no prompt. It records canvas history entry 11,
  then for every layer in the display order (hidden ones too) does what
  Clear Layer does: saves the first-op index, matrix and zoom (0x48 bytes)
  as layer history 11, moves the first-op index to the end and resets the
  matrix to identity and zoom to 1. One undo step. If "scale pen with
  zoom" is on, it also resets the pen scale (`ZoomPenWidth`). Wascawy
  appends Clear Layer's whole-layer cut to each layer.
- **Flip Canvas** (`appProcessFlipCanvas`, 4 horizontal, 5 vertical) and
  **Flip Layer** (`appProcessFlipLayer`): a scale transform (type 3) of
  (−1, 1) or (1, −1) about the window centre (window size × 0.5), applied
  through `gfxInitCanvasXform`/`gfxFinalizeCanvasXform` (the view only)
  or `gfxInitLayerXform`/`gfxFinalizeLayerXform` (the active layer, as
  the layer tools do; refused for a hidden layer).
- **+ / −** (`hotkeyDiscreteScaleUp`/`Down` → `appProcessDiscreteXform`
  0/1): a view scale of 1.5 or 2/3 about the window centre. Its other
  cases (2–3 rotate ±45°, 4–7 pan ±100 px) aren't used by these keys. It also
  deselects the current pin (`_appGUIGotoNonePin`; Wascawy's pin
  buttons have no "none" state) and, with "scale pen with zoom" on,
  scales the pen. All of these first finish an ongoing transform
  (`ResolveOngoingActions`).
- **Space drags** (`_hotkeyStartPan/Zoom/Rotate` →
  `_appProcessStartXformShortcut` 0/1/2): switch to a temporary tool,
  pan 9, zoom 8, rotate 10, or with a layer tool (11–13) chosen the layer
  versions (+3), so Space alone moves the layer then; the previous tool
  comes back afterwards.
- **Restore Defaults** items call `_appRestorePreference` with 0 (pens),
  2 (paper), 3 (layout; first turning the interface back on if hidden).
  `PreferenceMgr::reset` runs the reset handlers; layout and all (3, 4)
  also call `GUIManager::restoreDefaultLayout` (default panel positions,
  then every panel and tool group shown). All (4) first runs
  `_appProcessRestoreAllDefaults`: default canvas attributes, default
  pen and eraser, the brush tool, pen scaling off, all panels shown.
- **View All Strokes** (`_menuCenterAndScale` →
  `_appProcessCenterAndScaleArtwork`): takes the strokes' bounding box on
  screen (`gfxGetCanvasAttrs` flag `0x40000`) and, if it isn't empty,
  calls `_appProcessShowScreenRectange`: scale = window ÷ box on the
  tighter side (no margin), scaled about the box centre, which then moves
  to the window centre; rotation is kept. If the view's scale ends up
  outside 1e-9..50000 it warns "Maximum point reached. Pan around to find
  strokes or choose a pin from the list." (the view still changes).
  Whether hidden layers count is unknown; Wascawy uses visible layers.
- **A** (`_hotkeyPinMap` → `_appProcessShowPins`): the same fit for the
  pins' screen bounding box (`_pinGetScreenBoundingBox`), then shows the
  pin markers (`__appGUIShowPins`).
- **Brush keys**: `_hotkeyDecrease/IncreasePenWidth` step the pen width
  by 1, clamped to 0 and 128; `_hotkeyPenOpacity1..9` set 0.1–0.9 and
  `_hotkeyPenOpacity0` sets 1.0, for the brush or eraser, whichever is
  active. (`_hotkeyDecrease/IncreasePenOpacity` step by 0.1, min 0.1,
  but have no key on the sheet.)
- **Export** (`_appProcessExportImageNew`): the attributes are set up
  once per run (`_SetDefaultExportImageAttrs`: the window's size, 72
  pixels/inch, format 2, all pins selected), then the size dialog and
  save panel (`_OpenExportImageWidget`), then
  `_appProcessWriteExportImages` with a progress window. Mode 2 writes
  one image per pin in a range (`genFilePinName`), otherwise one image of
  the current view. Wascawy renders the current view scaled by the image
  width ÷ window width (the size keeps the window's shape).
- **Save Selection As** (`_menuSaveSelectionAs`): refuses an empty
  selection ("The selection cannot be saved because the selection
  rectangle is empty"), notes "Saving selection does not save pins.
  Sorry." if there are pins, asks for a name ("Save Canvas Selection
  As"), then `_SaveCanvas` with the selection → `_gfxSaveCanvasRegion`:
  a new canvas with the same canvas attributes; for each layer index it
  adds a layer, copies the layer attributes (flag 7), copies the
  selection from that layer and pastes it at (0, 0) (in place). The file
  is written as container version 0x81 (no pins) and added to Open
  Recent. Wascawy writes 0x82 with no pins, keeps the display order, and
  keeps hidden layers' parts (Mischief's copy skips hidden layers).
- **Import Image** (`_menuImportImage`, `_appGetImportImageFile`,
  `_appProcessImportImage`): an open panel for .jpg/.jpeg/.png (type by
  extension: 1 JPEG, 2 PNG; PNG files over 140,000,000 bytes are refused,
  "The image file is too large!"). Refused with 20 layers ("The number of
  available layers has been exceeded"). Adds a layer, then a drawing op
  of type 6 (`_gfxInitDrawing`) with the file's bytes (embedded type 0
  JPEG, 5 PNG), centred in the window at the image's size, or scaled to
  95% of the window on the tighter side (truncated to whole pixels),
  angle 0. Then the place-image mode (tool 14, the previous tool kept):
  the same centre/size/angle state as the selection transform (tool 15,
  `_appProcessInitXformSelection`), and `_gfxUpdateDrawing` rewrites the
  op's centre, size and angle (ops 5–7: rectangle, ellipse, image share
  that layout, so action `0x07`'s "unknown" field is the angle). Errors
  ("Image size too large for available CPU/GPU memory", "An unsupported
  image file has been selected") undo it. In `samples/image.art` the
  second image was scaled while placing (1170×750 stored at 608×390) and
  the rotation was done with the layer tools afterwards. Wascawy places
  by moving and scaling only (the angle's units aren't known), and
  decides PNG or JPEG by content.
- **Window Opacity** (`_menuToggleOpacity`): `setOpaque:NO` and
  `setAlphaValue:` with the saved opacity, or back to opaque at 1.0;
  Increase/Decrease step it by 0.05 (`_appIncrease/DecreaseWindowOpacity`:
  max 1.0, min 0.4) only while it's on.

Dialogs:

- **Preferences** (`SketchPreferences.nib`): Cursor (Brush Size,
  Crosshair, None, System); Freehand curve smoothing (Default, Smooth,
  Smoother, Smoothest); Scale brush width with canvas zoom (On/Off);
  Collect usage and performance data (skip); Show splash screen on launch;
  buttons Defaults, Cancel, OK.
- **Export Document Size** (`SketchImageWidth.nib`): size in pixels (width,
  height) or in inches with a resolution in pixels/inch, then Next; the
  save panel's accessory offers JPEG, PNG or Photoshop (.psd).
  Handlers (`SketchPreferencesController`): the cursor's tags 1–4 (Brush
  Size, Crosshair, None, System) become cursor types 15, 2, 0 (cursor off)
  and 1; `_appSetToolCursor` uses it for tools 1–6 (drawing) and fixed
  cursors for the others. The brush-size cursor is a circle the pen's
  width ÷ the backing scale across (`_appSetBrushSizeCursor`). Smoothing
  levels 0–3 reach `gfxSetCanvasAttrs` (flag 0x10000), which sets the
  curve-fit passes to 4, 8, 16 or 24. Scale With Zoom on: zoom changes
  multiply a factor (`+0x4a44`, also set when going to a pin) and
  `BrushPresets::getBrush` multiplies both widths by it, the largest kept
  within 2–128 and the smallest at most 128; the brush panel shows the
  unscaled widths. Turning it off resets the factor to 1 and clamps every
  preset's widths to 2–128. Defaults: System cursor, Default smoothing,
  scaling off, splash on.
- **Global Pen Scale** (`SketchGlobalPenScale.nib`): a slider and value,
  Default, Cancel, OK. Not in any menu; how it's opened is unknown.

Drawing playback: not in 2.1.5. A key press runs the binding's
name as a script command (`Hotkeys::RespondToKeyPress` →
`ScriptInterpreter::ExecuteScript`). Every working shortcut has a default
key (`_appSetDefaultKeyBindings`), a command (`_appRegisterScriptCommands`)
and a Hotkeys-dialog label (`_appSetCommandNames`). `playbackDrawing` has
only the key, P with all four modifier flags set (likely ⌃⌥⇧⌘P), so
pressing it runs a command that doesn't exist. No function or string
name suggests replaying a drawing over time (searched: playback, replay,
animat, history, timelapse, movie, video), so there's no pacing or camera
behaviour to match. Unknown: whether an earlier version had playback (the leftover
key would fit a removed feature as well as an unfinished one).

## Not yet examined

- `ReadOpFromByteStream` (a long function): confirm
  action layouts, `0x08`, `0x03` vs `0x04`.
- `ReadCanvasFromByteStream`: header and unknown fields.
- `MakeMarkerCellVertices`, `RenderDrawingOperation`, `RenderDrawingLayer`,
  `RenderCanvasLayer`, `RenderCanvasPaper`, `GetPaperTexture`: depth setup,
  layer compositing, paper.
- `CurveFitPointList`, `TessellateVexel` details.
- `canvasZoomFactor` (canvas field at `+0x74`) and how pen/layer matrices
  and zoom combine into `scale`.
- Wacom/tablet input path (`WacomTouchDevice`, `appMotionCB`): how pressure
  is sampled and smoothed.
