# Mischief `.art` file format

Status: **reading works for the known layout**; tested against one small
sample only. Source: m1el's `artparser.py`
(<https://github.com/m1el/mischief-re>, MIT), checked and extended here.
Implementation: `crates/art-format`.

All integers and floats are little-endian unless stated otherwise.

## Container

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | Magic: `c5 b3 8b e9` or `c5 b3 8b e7` (difference unknown) |
| 4 | 4 | Container version: `0x81`, `0x82`, or any value with low byte `0` |
| 8 | n | Unknown header bytes: 8 (`..00`), `0x1c` (`0x81`), `0x21` (`0x82`) |
| | | Version `0x82` only: pins (below) |
| | 4 | Compressed block length |
| | len | Compressed block |

Version `0x81` header bytes in the empty sample, as `u32`s:
`0x00020020, 0, 0x00010003, 0, 1.0f, 0, 2`. Possibly thumbnail or window
info; unknown.

**Pins** (`0x82`): `u32` count, then each pin: 4x4 `f32` matrix, `u32`
name length, name bytes (NUL-padded UTF-8).

## Compressed block

`u32` decompressed length, then a **raw LZMA1 stream** with the default
properties lc=3, lp=0, pb=2. No properties header or dictionary size is
stored; any dictionary at least as large as the data decodes it.

Evidence: the binary contains the LZMA SDK (`LzmaCompress`, `LzmaEncode`,
`LzmaDecode`, `LzmaUncompress`), and Python's `lzma` module decodes the
sample when given a synthetic `.lzma` header (`5d`, dictionary size,
`u64` length). m1el's decoder is a by-hand reconstruction of LZMA.

**Writing:** `art_format::write` serialises a document exactly as it was
read (all samples round-trip byte for byte, including the occasional
"−0" stroke step) and compresses it with a literal-only LZMA1 encoder
(`src/compress.rs`). Python's `lzma` module decodes the output, and
Mischief 2.1.5 opens rewritten files (`examples/art-rewrite.rs`) and shows
them unchanged: strokes, layers, sketch layers, images, paper. It also
opens new documents drawn in Kurrawong (`crates/engine/src/editor.rs`). Output
is 10–20% larger than Mischief's, more for files with embedded images,
because there's no match finding yet.

## Document (decompressed)

| Offset | Type | Field |
|---|---|---|
| 0x00 | u32 | Document version (2 in sample) |
| 0x04 | u32 | Active layer |
| 0x08 | u32 | Paper texture present (1 = `images[0]` is the texture; inferred) |
| 0x0c | rgb (3 bytes) | Paper colour |
| 0x0f | f32 | Paper texture strength (not alpha; inferred) |
| 0x13 | 4 × u32 | Unknown (1, 1, 0, 0 in sample) |
| 0x23 | pen | Current pen (below) |
| 0x42 | u32 | Unknown (4 in sample) |
| 0x46 | u32/f32 | Unknown (1.0 in sample) |
| 0x4a | 16 × f32 | View matrix (export pixel = view × layer × point) |
| 0x8a | f32 | View zoom |
| | u32 + n × u32 | Layer display order |
| | u32 + n × layer | Layers |
| | u32 + n × image | Images |
| | u32 + n × action | Action log |
| | u32 + n × sketch layer | Sketch layers (below) |

**Pen:** `u32` brush type, rgb color, `f32` noise, size, size_min,
opacity, opacity_min, `u32` is_eraser. Brush types: 0 marker, 1 pencil,
2 chisel (45° calligraphy nib). `size_min` and `opacity_min` are pressure
sensitivity amounts: the min-to-max ratio is `1 − value` (see re-notes).

**Layer:** `u32` visible, `f32` opacity, 256-byte NUL-padded name,
`u32` unknown (called `action_count` by the reference, but 392 in a file
with one action), 4x4 matrix, `f32` zoom.

**Image:** `u32` type (0 JPEG, 5 PNG), `u32` length, data.

**Sketch layer** (after the action list): `u32` layer index, `u32` action
count, then actions stored as code + payload **without** the layer field.
Sketch layers are hidden layers named "Sketch Layer" holding copies of the
strokes a selection was cut or copied from; paste actions draw from them.
Files with no cut/copy end with a count of 0 (the trailing `u32` 0 seen
in earlier samples).

## Actions

Each action: `u32` layer, `u32` code, then a code-specific payload. Sizes
are not stored, so an unknown code stops parsing.

| Code | Name | Payload |
|---|---|---|
| 0x01 | Stroke | `u32` point count, first point (3 × f32: x, y, pressure), then count−1 five-byte steps |
| 0x02 | Line | 2 points (3 × f32 each) |
| 0x03 | Polyline (open) | `u32` count, points (3 × f32) |
| 0x04 | Polygon (closed) | same as 0x03; drawn back to the first point |
| 0x05 | Rectangle | center x, center y, w, h, angle (f32) |
| 0x06 | Ellipse | center x, center y, width, height, angle (f32); drawn with radii width/2, height/2 (see re-notes) |
| 0x07 | Draw image | dst center (2 × f32), dst size (2 × f32), `u32` unknown (0), src size (2 × u32), `u32` image id: a rectangle on the layer, through the pen transform |
| 0x08 | Add layer | `u32`, meaning unknown: a layer was created |
| 0x0c | Merge layer | `u32` from layer, f32 src opacity, f32 dst opacity, matrix, zoom: composite `from` onto this layer |
| 0x0d | Layer transform | matrix, zoom; undo history, the header holds the final layer matrix |
| 0x0e | Cut | rect `[x, y, w, h]` (layer units, y up): clear it |
| 0x0f | Paste | `u32` from (sketch) layer, rect, matrix, zoom, matrix, zoom: draw the sketch clipped to rect, placed by the second matrix |
| 0x33 | Pen transform | matrix, zoom: maps the following strokes **and shapes** from the view they were drawn in to the layer; zoom also scales the brush |
| 0x34 | Pen settings | `u32` brush type, noise, size, size_min, opacity, opacity_min |
| 0x35 | Pen color | rgb |
| 0x36 | Eraser | `u32` bool |

**Stroke step** (5 bytes): `u32` bits then one `u8`.

| Bits | Meaning |
|---|---|
| 0–13 | \|dx\| in 1/32 units |
| 14 | dx negative |
| 15–28 | \|dy\| in 1/32 units |
| 29 | dy negative |
| 30–31 | top 2 bits of the 10-bit pressure (0–1023) |
| `u8` | low 8 bits of the pressure |

Note: m1el's Rust port reads the dy sign from bit 20, which is inside the
dy magnitude. The Python version's bit 29 matches the layout.

Both of m1el's parsers swap the pressure bits (byte as the high part).
That makes pressure jump by ~0.9 between neighbouring points whenever the
top bits change; read as above it changes smoothly, and renders match
Mischief's export.

In all sample strokes the first point's pressure is exactly 20/255
(0.0784), so it is probably a fixed value rather than a measurement.

The sign bits can be set on a zero magnitude ("−0"); writers must keep
them to reproduce a file exactly.

A stroke with point count 0 is rejected: the two references disagree on
whether a first point follows, and no sample shows it.

## Open questions

- Header bytes (all three variants) and the two magic numbers
- Document fields `0x13`–`0x1f`, `0x42`, `0x46`
- Layer `unknown_count`
- Brush type values, and how noise, size_min and opacity_min apply
- Action `0x08`'s argument; shape angle (always 0 so far); the paper transform
- Whether stroke positions accumulate in `f32` or `f64` in Mischief
