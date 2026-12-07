# Wascawy

A remake of the Mischief drawing app (infinite canvas, pressure-sensitive
strokes) that runs natively on Apple Silicon and Linux, Android under way,
and Windows and iOS later.

The name is *rascally* the way a cartoon hunter says it: a nod to
Mischief. The app ID is `io.github.wascawy.Wascawy`.

## Plan

| Layer | Tech |
|---|---|
| Engine | Rust, no Qt: document model, `.art` files, action replay, strokes, brushes |
| Canvas | Small C++ `QQuickRhiItem`: GPU drawing and tablet input, connected via `cxx` |
| App model | CXX-Qt (may move to Qt Bridge for Rust after its 1.0) |
| UI | QML (Qt 6.12) |

## Layout

- `apps/wascawy`: the app (Qt 6 / QML, GPU renderer): open, draw and save `.art` files
- `crates/engine`: replay, CPU reference renderer, GPU scene builder
- `crates/ffi`: C++ bridge for the app (`cxx`)
- `crates/art-format`: reader and writer for Mischief `.art` files
  (`cargo run -p art-format --example art-dump -- file.art`)
- `packaging/flatpak`: the Linux Flatpak (manifest, offline crate sources)
- `docs/art-format.md`: what is known about the file format
- `docs/re-notes.md`: reverse-engineering notes on the original app
- `docs/pen-wobble.md`: why slow pen strokes wobble on AES pens, and a possible fix

## Licence

Wascawy is licensed under the [Mozilla Public License 2.0](LICENSE)
(MPL-2.0). Each source file carries the MPL's notice; parts derived from
other projects keep their own notices (see Credits).

## Credits

The `.art` decompressor and layout come from m1el's
[mischief-re](https://github.com/m1el/mischief-re) (MIT); see
`crates/art-format/NOTICE.md`. Mischief is a product of Made With
Mischief, Inc.; this project is not affiliated with it and uses none of its
code or assets.
