# Kurrawong

A remake of the Mischief drawing app (infinite canvas, pressure-sensitive
strokes) that runs natively on Apple Silicon and Linux, with Windows, iOS
and Android later.

The name is a respelling of *currawong*, a bold, clever and noisy
Australian bird; the K nods to the Qt/KDE family of apps.

## Plan

| Layer | Tech |
|---|---|
| Engine | Rust, no Qt: document model, `.art` files, action replay, strokes, brushes |
| Canvas | Small C++ `QQuickRhiItem`: GPU drawing and tablet input, connected via `cxx` |
| App model | CXX-Qt (may move to Qt Bridge for Rust after its 1.0) |
| UI | QML (Qt 6.12) |

## Layout

- `apps/kurrawong`: the app (Qt 6 / QML, GPU renderer): open, draw and save `.art` files
- `crates/engine`: replay, CPU reference renderer, GPU scene builder
- `crates/ffi`: C++ bridge for the app (`cxx`)
- `crates/art-format`: reader and writer for Mischief `.art` files
  (`cargo run -p art-format --example art-dump -- file.art`)
- `docs/art-format.md`: what is known about the file format
- `docs/re-notes.md`: reverse-engineering notes on the original app
- `docs/pen-wobble.md`: why slow pen strokes wobble on AES pens, and a possible fix

## Credits

The `.art` decompressor and layout come from m1el's
[mischief-re](https://github.com/m1el/mischief-re) (MIT); see
`crates/art-format/NOTICE.md`. Mischief is a product of Made With
Mischief, Inc.; this project is not affiliated with it and uses none of its
code or assets.
