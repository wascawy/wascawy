# Wascawy

A remake of the Mischief drawing app (infinite canvas, pressure-sensitive
strokes) that runs natively on macOS, Linux, Android and iPadOS, with
Windows later. It draws with a pen (pressure from Wacom-style tablets,
Apple Pencil, Sidecar and Boox e-ink pens), the mouse or a finger; two
fingers pan, zoom and rotate the canvas.

The name is *rascally* the way a cartoon hunter says it: a nod to
Mischief. The app ID is `io.github.wascawy.Wascawy`.

## Platforms

| Platform | Status | How to build |
|---|---|---|
| macOS 14.4+ (Apple silicon and Intel) | The main development platform. Universal `.dmg` and `.pkg`, signed ad hoc until a Developer ID is set up | Homebrew Qt for development; `apps/wascawy/mac-package.sh` for packages |
| Linux | Built and tested in CI (Fedora); a Flatpak bundle | CMake; `packaging/flatpak` |
| Android 9+ (arm64) | Runs on phones, tablets and Boox e-ink tablets (tested on a Nova3); not on Google Play yet | `apps/wascawy/android-build.sh` |
| iPadOS 17+ | Runs on iPads (iPadOS 17 needs Qt 6.11; Qt 6.12 needs 18) and the simulator; not on the App Store yet | `apps/wascawy/ios-build.sh` |
| Windows | Later | |

Build steps, requirements and platform notes are in
[`apps/wascawy/README.md`](apps/wascawy/README.md).

## Plan

| Layer | Tech |
|---|---|
| Engine | Rust, no Qt: document model, `.art` files, action replay, strokes, brushes |
| Canvas | Small C++ `QQuickRhiItem`: GPU drawing and tablet input, connected via `cxx` |
| App model | C++ (`DocCanvas`), exposed to QML, calling the Rust engine through `cxx`; CXX-Qt or Qt Bridge for Rust (after its 1.0) may replace it later |
| UI | QML (Qt 6.12) |

## Layout

- `apps/wascawy`: the app (Qt 6 / QML, GPU renderer): open, draw and save `.art` files
- `crates/engine`: replay, CPU reference renderer, GPU scene builder
- `crates/ffi`: C++ bridge for the app (`cxx`)
- `crates/art-format`: reader and writer for Mischief `.art` files
  (`cargo run -p art-format --example art-dump -- file.art`)
- `apps/wascawy/android`, `ios`, `macos`: per-platform resources (launcher
  icons, Info.plist, entitlements); the build and packaging scripts are
  beside them in `apps/wascawy`
- `packaging/flatpak`: the Linux Flatpak (manifest, offline crate sources)
- `docs/art-format.md`: what is known about the file format
- `docs/re-notes.md`: reverse-engineering notes on the original app
- `docs/pen-wobble.md`: why slow pen strokes wobble on AES pens, and a possible fix

## Licence

Wascawy is licensed under the [Mozilla Public License 2.0](LICENSE)
(MPL-2.0). Each source file carries the MPL's notice; parts derived from
other projects keep their own notices (see Credits).

Every build carries `LICENCES.txt`, made by `packaging/licences.py`: this
licence and those of Qt, the third-party code inside Qt and the Rust
crates. The app shows it in Help ▸ Licences, and the .dmg, the Windows zip
and Linux installs have it beside the app.

## Credits

The `.art` decompressor and layout come from m1el's
[mischief-re](https://github.com/m1el/mischief-re) (MIT); see
`crates/art-format/NOTICE.md`. Mischief is a product of Made With
Mischief, Inc.; this project is not affiliated with it and uses none of its
code or assets.
