# Wascawy

Still making mischief in 2027.

> “I aim to misbehave.”\
> — Malcolm Reynolds, *Serenity*

<img src="docs/screenshots/ipad.jpeg" alt="Wascawy on an iPad: a kookaburra drawing on the canvas, with the colour, brush, tool and layer panels around it" width="420">

Wascawy is a digital art programme with infinite zoom and infinite canvas - it aims to work like the Mischief app, without using any of the original’s code or assets. (In particular, it does not use Adaptively Sampled Distance Fields.)

Pressure sensitivity has been confirmed in development on these platforms:
- macOS with a Sidecar iPad and Apple Pencil
- Linux (Bluefin on a Dell Latitude 7320 2-in-1) with matching stylus
- (Coming soon) Boox Nova with Wacom stylus
- (Coming soon) iPad with Apple Pencil

You can also draw with the mouse or a finger, and two fingers pan, zoom and rotate the canvas.

It faithfully reads and writes .art files, and should work on historical Mischief files. Please ensure you back up any existing artwork before opening in Wascawy!

Wascawy should work on macOS, Linux and probably Windows (I have briefly checked this platform runs but I don’t have any Windows machines). Android and iPadOS are absolutely on the roadmap, so watch this space!

The app ID is `io.github.wascawy.Wascawy`.

## Download

Builds for macOS, Windows and Linux are on the
[Releases](https://github.com/wascawy/wascawy/releases) page:

- macOS: a `.dmg`, signed and notarised by Apple.
- Windows: a portable `.zip`. It isn't signed yet, so Windows SmartScreen
  may warn you before it runs.
- Linux: a Flatpak bundle (`flatpak install --user <file>.flatpak`).

`SHA256SUMS` lists each file's checksum.

## Status and support

Wascawy is in **alpha** and is a personal project, supported on a best-effort
basis. Expect rough edges, and keep copies of any drawings you care about.

- Found a bug, or a drawing that opens or looks wrong? Please
  [open an issue](https://github.com/wascawy/wascawy/issues/new/choose).
- Want to help? See [CONTRIBUTING.md](CONTRIBUTING.md).
- Security problems: see [SECURITY.md](SECURITY.md); please don't open a
  public issue.

## Platforms

| Platform | Status | How to build | Installation |
|---|---|---|---|
| macOS 14.4+ (Apple silicon and Intel) | The main development platform. Universal `.dmg` and `.pkg` | Homebrew Qt for development; `apps/wascawy/mac-package.sh` for packages | Download and install the .dmg or .pkg |
| Linux | Built and tested in CI (Fedora); a Flatpak bundle | CMake; `packaging/flatpak` | `flatpak install --user <flatpak>` |
| Android 9+ (arm64) | In development - tested on a Boox Nova3 e-ink tablet; not on Google Play yet | `apps/wascawy/android-build.sh` | TBD |
| iPadOS 17+ | In development - tested on an iPad; not on the App Store yet | `apps/wascawy/ios-build.sh` | TBD |
| Windows | Built in CI, but barely tested; a portable app | | Unzip package and run the .exe |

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
`crates/art-format/NOTICE.md`. Mischief is a trademark of Foundry; this
project is not affiliated with Foundry and uses none of Mischief's code or
assets.

Wascawy is provided as is, without warranty of any kind (see sections 6
and 7 of the [licence](LICENSE)). Back up your artwork.
