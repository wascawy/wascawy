# Wascawy app

Qt 6 / QML app with a GPU renderer for Mischief documents: open, draw,
undo and save `.art` files.

The window follows Mischief's layout: the canvas fills it and panels
float on top, each docked to the nearest corner (drag the dotted grip to
move one; the corner button switches between its compact and full form).
The icons and styling are Wascawy's own; the panel font is Roboto, as in
Mischief (`fonts/`, Apache 2.0, from googlefonts/roboto-2).

- Colour (top left): saturation/value square and hue bar, or a hue ring
  with RGB and hex fields; palettes of 18 swatches, as in Mischief (click
  an empty swatch to save the colour, right-click to clear it). The full
  panel lists up to 8 palettes: click one to make it active (the compact
  panel shows it), double-click to rename, the bin deletes it.
- Brushes (bottom left): six brush and six eraser slots (marker, pencil,
  chisel), size and opacity, min/max size for pressure, 15 presets. The
  previews are drawn by the engine's reference renderer.
- Tools (right): zoom, pan and rotate the view; brush; eraser; colour
  picker (reads the canvas as shown; I); shapes (U: line, rectangle,
  ellipse, polyline, polygon, drawn with the current pen as Mischief
  records them; a rectangle or ellipse stays editable with the
  selection's handles until a press elsewhere, Return or Escape);
  selection (M: drag a rectangle, Shift for a square;
  drag inside it to move it, a corner to scale it, just outside a corner
  to rotate it; Return or a press elsewhere finishes); undo; redo.
- Cut, copy, paste and deselect (Edit menu, Cmd+X/C/V/D): pasting puts
  the copy on a new layer, centred, and chooses the layer move tool, as
  Mischief does. Files keep Mischief's sketch layers and paste actions.
- Layers and pins (bottom right): add, select, show/hide, rename
  (double-click), reorder, set opacity of, merge down, clear and delete
  layers; thumbnails show each layer's content scaled to fit (rendered on
  a worker thread after a pause in editing); add, delete and go to pins
  (saved views).
- Input: pen (window tablet events, plus the macOS native fallback when Qt
  delivers the pen as a mouse) or left mouse button. Middle button or
  Space + drag pans (Space + Cmd/Ctrl + drag zooms, Space + Shift + drag
  rotates; with a layer tool chosen they move, scale or rotate the
  layer); two-finger scroll pans; pinch or Cmd/Ctrl + scroll
  zooms. On touch screens one finger draws like the mouse and two fingers
  pan, pinch-zoom and, once they've turned 8°, rotate (a second finger drops what the first started;
  touches during a pen stroke are ignored). Keys follow Mischief's shortcut sheet: B brush, E eraser, I colour
  picker, U shapes, M selection, Z zoom, H pan, R rotate, + / − zoom in
  and out, Tab hides the interface; pins: P new, L next, J previous,
  Cmd+L last, Cmd+J first.
- Brush keys: `[` or X smaller, `]` or C larger (1 px), 1–9 and 0 set
  the opacity to 10–90% and 100%; A fits all pins in the window.
- Menus follow Mischief's (see `docs/re-notes.md`, "Menus and
  shortcuts"; Cmd is Ctrl on Linux). macOS shows them in its menu bar;
  on Linux and Windows they open from a menu button, as in GNOME apps,
  which suits tablets: the top button of the tool strip, F10, or, while
  the tool strip is hidden, a button in the top right corner (it stays,
  dimmed, when Tab hides the interface). Panel Size enlarges these menus
  too. File (New, Open, Open Recent (five
  files), Save, Save As, Save Selection As (every layer's part of the
  selection, in place, as a new drawing), Import Image Cmd+I (a PNG or
  JPEG on a new layer, centred, shrunk to 95% of the window if larger;
  drag it or its corners, then click outside or press Return), Export
  Image Cmd+E (the
  current view as PNG or JPEG, sized in pixels or inches at a
  resolution); Quit on Linux), Edit (Undo, Redo, Clear Canvas,
  Reset Canvas View Cmd+R (the plain view: no zoom, rotation or pan, as
  Mischief; Cmd+0 also works), View All Strokes
  Shift+Cmd+R, Flip Canvas Horizontally/Vertically Cmd+F/U, Deselect,
  Cut, Copy, Paste, Transform Selection Cmd+T, Restore Defaults ▸
  Brushes, Layout, All), Layers (New Layer Shift+Cmd+N, Delete Layer,
  Flip Layer Horizontally/Vertically Shift+Cmd+F/U, Move Layer Up/Down
  Cmd+]/[, Merge Layer Down Shift+Cmd+E), Window (Activate Window Opacity
  Cmd+W, a see-through window for tracing, with > / < to change it;
  Hide Interface, Restore Layout, Color/Brush/Layer Panel and Toolbar toggles, Panel
  Size) and Help (Wascawy Help opens this README, Shortcut Keys shows a
  sheet of keys, About; About is in the application menu on macOS).
  Preferences (Cmd+K; application menu on macOS, end of Edit on Linux),
  in pages, each with a button restoring its defaults. Drawing: the
  cursor while drawing (brush size circle, crosshair, none or the
  system arrow), freehand curve smoothing (Default, Smooth, Smoother,
  Smoothest: 4, 8, 16 or 24 curve-fit passes, as Mischief), and Scale
  Brush Width with Canvas Zoom (the pen's sizes follow the zoom from when
  it was turned on or the drawing opened, within 2–128 px). Pen: the
  pressure curve, edited on a graph with a pad to try it on, and presets
  (docs/pressure-curves.md). Interface: the language. New,
  Open and Quit offer to save unsaved changes first.
- Saving: Save As writes an `.art` file (via a temporary file, so a failed
  save can't damage an existing drawing). Opened files are never
  overwritten until you choose Save As.
- Each panel is scaled to Mischief's size (measured from its screenshots);
  View ▸ Panel Size enlarges them all: Small (Mischief, default), Medium, Large.
  Panels stay inside the window, and two panels that would run into each
  other (one above the other, or side by side) shrink together just
  enough to fit, down to half size, when the window is small.
- Brush slots, swatches, the colour, panel size and Preferences are kept in the app's settings
  (Qt `Settings`).

Checked 2026-12-02 on macOS: drawing with Apple Pencil via Sidecar and
with the trackpad works, and Mischief 2.1.5 opens files drawn and saved in
Wascawy and shows them correctly.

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

The first configure needs network access: CMake fetches Corrosion from
GitHub and cargo fetches the crates.

```sh
# macOS (Homebrew Qt 6.12)
cmake -S apps/wascawy -B target/wascawy-build -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_PREFIX_PATH=/opt/homebrew/opt/qt
cmake --build target/wascawy-build -j 8
open target/wascawy-build/wascawy.app --args /path/to/drawing.art

# Linux: Qt 6.8+ with Quick, Quick Controls 2, ShaderTools, LinguistTools and private headers
# (Fedora: qt6-qtbase-private-devel qt6-qtdeclarative-devel qt6-qtshadertools-devel
# qt6-qttools-devel), then
cmake -S apps/wascawy -B target/wascawy-build -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build target/wascawy-build -j
target/wascawy-build/wascawy /path/to/drawing.art
```

On an immutable Fedora (Bluefin/Silverblue), install the packages in a
distrobox and run the commands there (`distrobox enter <box> -- ...`),
calling `/usr/bin/cmake` explicitly: the host PATH (e.g. a Homebrew cmake)
leaks into the container.

### Opening `.art` files from the file manager

- macOS: the bundle declares `.art` as a document type (`Info.plist.in`,
  Qt's template plus `CFBundleDocumentTypes` and an imported type
  `io.github.wascawy.mischief-art`). Finder sends files as open events,
  not arguments; `FileOpener` keeps one that arrives before the window is
  ready, and later ones go through the unsaved-changes prompt. To make
  Wascawy the default over Mischief: Get Info on an `.art` file, Open
  With, Change All.
- Linux: `cmake --install` adds the MIME type `application/x-mischief-art`
  (`io.github.wascawy.Wascawy.xml`, told apart from AOL's `image/x-jg`
  `.art` by the magic number) and `MimeType=` in the desktop file. After
  a plain install, run `update-mime-database <prefix>/share/mime` and
  `update-desktop-database <prefix>/share/applications`.

Linux packaging: a Flatpak, see `packaging/flatpak/README.md`.

The app binary is `target/wascawy-build/wascawy.app/Contents/MacOS/wascawy`
on macOS and `target/wascawy-build/wascawy` on Linux; the commands below
use the macOS path.

`--screenshot out.png [file.art]` saves an image of the window after start-up.
`WASCAWY_SETTINGS=<name>` keeps the settings (brushes, panels, recent
files) under another name, so checks don't change the real ones; on
macOS they land in `io.github.wascawy.<name>.plist` (remove it with
`defaults delete io.github.wascawy.<name>`).
`WASCAWY_MENU_BUTTON=1` uses the menu button instead of the menu bar on
macOS, to check the Linux/Windows menus there.

Checked 2026-12-03 on Linux (Fedora 45 distrobox, Qt 6.11.2, Wayland): builds
and starts (`--screenshot`). Pen drawing, open/save and `--export` have not
been checked on Linux yet.

### macOS packages

`mac-package.sh` builds the release: a universal (arm64 + x86_64)
`Wascawy.app` with Qt bundled, `Wascawy-<version>.dmg` (drag to
Applications; the download) and `Wascawy-<version>.pkg` (installs into
`/Applications`; the form the Mac App Store takes), in
`target/mac-release/dist`:

```sh
sh apps/wascawy/mac-package.sh            # Developer ID entitlements
sh apps/wascawy/mac-package.sh --sandbox  # App Sandbox (Mac App Store)
```

It needs:

- **Qt's own macOS build**, not Homebrew's (which is arm64-only and built
  for the running macOS): `aqt install-qt mac desktop 6.12.1 clang_64 -m
  qtshadertools -O ~/Qt`. Qt 6.12 runs on macOS 14.4 and later, so the app
  does too.
- rustup with `rustup target add aarch64-apple-darwin x86_64-apple-darwin`.
  Corrosion builds the Rust library for one target, so the script builds
  once per architecture and merges the executables with `lipo`
  (`MAC_ARCHS=arm64` for an Apple-silicon-only build).

`macdeployqt` bundles Qt with `-appstore-compliant`; its errors about
`libmimerapi.dylib` and the skipped SQL plugins are harmless (Wascawy
doesn't use SQL).

Signing is ad hoc unless `MAC_SIGN_IDENTITY` is set: fine on your own
Macs, but Gatekeeper warns on others. With a Developer ID:

- `MAC_SIGN_IDENTITY="Developer ID Application: Name (TEAMID)"` signs the
  app and the .dmg with the hardened runtime (left off for ad hoc
  signatures, which have no team, so the runtime wouldn't load Qt's
  frameworks).
- `MAC_INSTALLER_IDENTITY="Developer ID Installer: Name (TEAMID)"` signs
  the .pkg.
- `NOTARY_PROFILE=<profile>` notarises and staples the .dmg and .pkg
  (make the profile once with `xcrun notarytool store-credentials`), or
  `NOTARY_KEY=<path to .p8> NOTARY_KEY_ID=… NOTARY_ISSUER=…` with an App
  Store Connect API key, as CI does. The .pkg is only notarised when
  `MAC_INSTALLER_IDENTITY` signs it.

The entitlements are in `macos/`: `Wascawy.entitlements` (none needed so
far) and `Wascawy-sandbox.entitlements` (the App Sandbox with access to
files the user picks, and app-scoped bookmarks: Qt 6.11+ saves one for
each file a dialog or Finder hands over, so Open Recent reopens them
after a restart, here and on iPadOS). For the Mac App Store the app also
needs Apple Distribution / Mac Installer Distribution identities and a
provisioning profile.

### iPadOS

`ios-build.sh` builds the app for the iPad simulator, or with `--device`
for an iPad, and with `--run` installs and starts it:

```sh
sh apps/wascawy/ios-build.sh --run                 # iPad simulator
WASCAWY_IOS_TEAM=<team ID> sh apps/wascawy/ios-build.sh --device --run
```

It needs:

- Xcode, selected with `xcode-select`, and its iOS platform
  (`xcodebuild -downloadPlatform iOS`) for the simulator.
- Qt for iOS at the same version as Qt for macOS (the host Qt):
  `~/Qt/6.12.1/ios` (devices) and `~/Qt/6.12.1/ios_simulator_arm64`.
  Qt 6.12 ships these as separate packages, which aqtinstall 3.3 doesn't
  know yet; Qt's online installer has them, or fetch the qtbase,
  qtdeclarative, qtsvg and qtshadertools archives listed in
  `https://download.qt.io/online/qtsdkrepository/mac_x64/ios/qt6_6121/qt6_6121_{device,simulator_arm64}/Updates.xml`
  and unpack each set into its folder.
- rustup with `rustup target add aarch64-apple-ios aarch64-apple-ios-sim`.

For an iPad: sign into Xcode with an Apple account (Settings > Apple
Accounts; a free personal team is enough for your own iPad, with builds
that expire after 7 days), pass its team ID as `WASCAWY_IOS_TEAM`, and
pair the iPad with Developer Mode on. For the simulator, `--run` also
opens its window: Xcode 27's Device Hub (Open Developer Tool > Device
Hub), or Simulator in earlier Xcodes. `IOS_DEVICE` and `IOS_SIMULATOR`
choose a device or simulator by name or UDID.

For TestFlight, `--testflight` archives a Release build and exports an App
Store `.ipa` into `target/ios-testflight/export`, and `--upload` sends it
to App Store Connect instead:

```sh
WASCAWY_IOS_TEAM=<team ID> sh apps/wascawy/ios-build.sh --testflight --upload
```

This needs a paid Apple Developer Program team, the bundle ID
`io.github.wascawy.Wascawy` registered as an App ID, and an app with it in
App Store Connect. Xcode makes the Apple Distribution certificate and
profile the first time. The upload goes as the Apple account signed into
Xcode, or with an App Store Connect API key of the App Manager role or
above (`ASC_KEY_PATH`, `ASC_KEY_ID`, `ASC_KEY_ISSUER`). Without `--upload`,
Transporter can send the `.ipa`. Uploads must come from `main` (fetched)
or a release tag, with no uncommitted changes, because App Store Connect
refuses a build number twice (see "Versions and build numbers"). The app declares no
non-exempt encryption (`ITSAppUsesNonExemptEncryption` in
`ios/Info.plist.in`), so uploads skip the export compliance question.
`ios/PrivacyInfo.xcprivacy` gives the reasons for the required-reason APIs
the binary uses, Qt's included: Qt is linked statically, so its frameworks'
manifests never reach the app. Check new ones with
`nm -u <app>/wascawy` when adding dependencies.

Qt 6.12 needs iOS 18. A build for iPads stuck on iPadOS 17 (a
6th-generation iPad, for one) uses Qt 6.11: set
`QT_ROOT=~/Qt/6.11.3 QT_IOS=~/Qt/6.11.3/ios`.

The build is iPad only (`TARGETED_DEVICE_FAMILY` 2) with its own
`ios/Info.plist.in`; in `CMakeLists.txt`, `MACOS` marks the Mac-only
parts (`APPLE` includes iOS).

### Android

`android-build.sh` builds an arm64 APK signed with a development key (made
on first use as `samples/android-dev.keystore`), and with `--install` or
`--run` installs it on the device `adb` sees:

```sh
sh apps/wascawy/android-build.sh --run
```

It needs:

- Qt for Android at **the same version as the host Qt** (Homebrew's, by
  default): `aqt install-qt all_os android 6.12.1 android_arm64_v8a -O ~/Qt
  -m qtshadertools qtimageformats` (aqtinstall; Qt ≥ 6.8 lists Android
  under `all_os`). After a `brew upgrade qt`, install the matching version
  and point `QT_ANDROID` at it.
- The Android SDK (Android Studio's SDK Manager) with **NDK 30.0.16248370**,
  the one Qt 6.12 was built with, plus Platform-Tools and a platform.
- rustup with `rustup target add aarch64-linux-android` (and
  `x86_64-linux-android` for an x86_64 emulator).
- A JDK: Android Studio's bundled one is used if `JAVA_HOME` isn't set.

`QT_ANDROID`, `QT_HOST_PATH`, `ANDROID_SDK_ROOT`, `ANDROID_NDK_ROOT`,
`BUILD_DIR` and `WASCAWY_KEYSTORE` override the defaults (macOS paths;
`~/Android/Sdk` on Linux).

Android-specific parts:

- `android/res/`: the adaptive launcher icon, generated from the icon
  SVGs by `icons/svg2vector.py` (see `icons/README.md`).
- `androidback.cpp`: Back closes an open menu or dialog; with none open
  the app goes to the background instead of quitting, keeping the
  drawing.
- Files: the system file picker returns `content://` URIs, so the app
  reads and writes files with Qt (`QFile`/`QSaveFile`) and the Rust engine
  only sees bytes. Open offers all files on Android, since the picker
  filters by MIME type and Android files `.art` as `image/x-jg`.
- The cxx crate's C++ is compiled by the `cc` crate, which gives clang an
  Android target without an API level; NDK r30 rejects that, so
  `CMakeLists.txt` passes `--target=aarch64-linux-android28` itself.
- Size: the APK is ~68 MB, ~25 MB compressed (native libraries are stored
  uncompressed so they load straight from it). About 12 MB is Quick
  Controls styles nobody uses (Material, Universal, Imagine, FluentWinUI3),
  pulled in by QtQuick.Dialogs; only a hand-kept
  `QT_ANDROID_DEPLOYMENT_DEPENDENCIES` list could drop them.

Checked 2026-12-07 on the API 37 arm64 emulator: draws (mouse, and Apple
Pencil pressure through Sidecar), opens and saves through the file
picker, Back, rotation, launcher icon. Not yet on a real device.
`adb shell input swipe` doesn't draw (taps work); the emulator window
needs the system's focus for mouse drags.

## Versions and build numbers

- **Version** (`0.1.0`): `project(... VERSION ...)` in `CMakeLists.txt`.
  It's what people see: About, the macOS/iPadOS bundles'
  `CFBundleShortVersionString`, Android's `versionName`, Windows'
  product version and the `.dmg`/`.pkg` names.
- **Build number**: the commits along `main`'s line
  (`git rev-list --count --first-parent HEAD`), worked out when CMake
  configures (and again whenever HEAD moves). The stores need it to go up
  with every upload: it's Android's `versionCode`, Apple's
  `CFBundleVersion`, the fourth part of the Windows version, and shown in
  About as "(build N)". A commit gets the same number wherever it's
  built; publish builds from `main` or a release tag (a branch counts its
  own commits). Without git history it's 0: a source archive, the
  Flatpak, or a shallow clone (which counts 1; CI fetches the full
  history). `-DWASCAWY_BUILD_NUMBER=N` sets it by hand.

To release a version:

1. On a branch, run `python3 packaging/bump-version.py minor` (or
   `patch`, `major`, or an exact `X.Y.Z`). It raises the version in
   `CMakeLists.txt` and adds a `<release version="X.Y.Z" date="today">`
   entry at the top of `io.github.wascawy.Wascawy.metainfo.xml`.
2. Replace the entry's TODO with what's new: it's the release notes and
   the changelog the Flatpak and software centres show. The release
   workflow won't build while the TODO is there. For an alpha or beta,
   add `type="development"` to the `<release>`: GitHub then gets a
   pre-release, and software centres show it as a development version.
3. Open a "Release X.Y.Z" pull request and merge it.
4. On that push to `main`, the Release workflow
   (`.github/workflows/release.yml`) sees a version with no release yet,
   builds the artefacts and makes a **draft** release for that commit,
   with `SHA256SUMS` and the metainfo entry as its notes. Only people
   with write access see drafts.
5. Check the draft (download and try the files).
6. Before publishing, make sure the entry's `date` is the day you'll
   publish: `bump-version.py` set it to the day of the bump, and software
   centres show it. If it's older, change it in a small pull request,
   merge, and rebuild the draft (below).
7. Publish the draft on GitHub. Publishing creates the tag `vX.Y.Z` on
   the commit the files were built from, and GitHub shows the publish
   date. Published releases are never changed: fix problems in a new
   version.

To fix something before publishing, merge the fix to `main`, then rebuild
the draft from main's latest commit: `gh workflow run release.yml --ref
main`. (Ordinary pushes to `main` leave an existing draft alone, so they
don't each spend a signed macOS build.)

### Release artefacts

| File | Built by |
| --- | --- |
| `Wascawy-X.Y.Z-macos.dmg` (universal) | `mac-package.sh` on a macOS runner |
| `Wascawy-X.Y.Z-windows-x64.zip` (portable) | `windows.yml` (windeployqt) |
| `Wascawy-X.Y.Z-linux-x86_64.flatpak` | `flatpak.yml` |

A dry run builds the same files without a release:
`gh workflow run release.yml --ref <branch>` on any branch but `main`, or
any pull request that changes the release workflow, `mac-package.sh` or
`packaging/release-notes.py`. The files are the run's artifact
`wascawy-X.Y.Z-release`.

Anyone can download a published release's files; drafts are visible
only to people with write access.

The macOS .dmg is signed ad hoc unless these repository secrets are set
(Settings → Secrets and variables → Actions); then it's signed with the
Developer ID and notarised:

- `MAC_CERTIFICATES_P12`, `MAC_CERTIFICATES_PASSWORD`: in Keychain Access,
  select both the **Developer ID Application** and **Developer ID
  Installer** certificates (with their private keys), export them as one
  `.p12` with a password, then `base64 -i certs.p12 | pbcopy` for the
  secret. Delete the `.p12` afterwards.
- `MAC_SIGN_IDENTITY`, `MAC_INSTALLER_IDENTITY`: their full names, as
  `security find-identity -v` lists them, e.g. `Developer ID Application:
  Name (TEAMID)`.
- `NOTARY_KEY`, `NOTARY_KEY_ID`, `NOTARY_ISSUER`: an App Store Connect API
  key (Users and Access → Integrations → App Store Connect API, role
  Developer): the downloaded `.p8` file's contents, its key ID and the
  issuer ID shown above the keys.

### Licences

The build writes `LICENCES.txt` (`packaging/licences.py`; Help ▸ Licences
shows it). Its Qt part comes from the SBOMs official Qt builds install in
`<Qt prefix>/sbom`, listing the third-party code in the Qt libraries and
plugins Wascawy bundles. Homebrew's Qt has none, so local builds only name
Qt's licence; release builds set `-DWASCAWY_REQUIRE_QT_SBOM=ON`
(`mac-package.sh`, the Windows workflow) and fail without them. When a Qt
or crate update brings a licence with no text yet, the build stops and
names it: add `packaging/licences/<SPDX id>.txt` from
[SPDX's licence list](https://github.com/spdx/license-list-data/tree/main/text).

## Translations

The UI's strings are US English (Mischief's wording) in `qsTr`/`tr`;
Qt Linguist's files are in `i18n/`: `wascawy_en_AU.ts` (Australian
spelling: Colour, Licence, centre) and `wascawy_en.ts`, which only holds
English plural forms. The app follows the system's languages, or the one
chosen in Preferences (`translations.cpp`); numbers in fields follow the
system's format either way (`numbers.js`).

- After changing strings in the code, collect them and commit `i18n/`:
  `cmake --build target/wascawy-build --target update_translations`.
  CI fails if that would change the strings a `.ts` file lists
  (`tests/check-ts-current.py`); untranslated strings are fine (they show
  in English).
- Translate with Qt Linguist (`linguist i18n/wascawy_<lang>.ts`). A new
  language: add it to `I18N_TRANSLATED_LANGUAGES` in `CMakeLists.txt`
  and run `update_translations`; Preferences lists it on its own.
- Sentences take `%1` arguments rather than being joined, and counts use
  `%n` plural forms; `//:` comments are notes for translators.
- macOS puts About, Preferences and Quit in the application menu by their
  text (Qt Quick's menus can't set a menu role), so each translation also
  gives the words those items start with (the `QCocoaMenuItem` context);
  the `menu_roles` test checks every translation's menus.
- The engine sends error codes, not text (`crates/ffi`), and the app
  translates them; names saved in files (Layer 1, Pin 1) stay English, as
  Mischief writes them.

## Tests

```sh
ctest --test-dir target/wascawy-build --output-on-failure
```

`tests/tst_canvas.cpp` drives the canvas in a real window with synthetic
mouse and key events: strokes and shapes against the same input given to
the editor directly, polyline clicks and keys, selections (marquee, cut,
copy, paste, and moving, scaling and rotating), the layer tools' matrices,
nudges and hidden-layer refusals, the colour picker, opening on a worker
thread, and thumbnails. It also checks the GPU renderer's cached drawing
and the layer-transform preview against drawing from scratch. Each sample
in `testdata/` (and in the uncommitted `samples/`, if present) adds a
`--benchmark` run, which fails if the cached image differs from a full
redraw by more than one level.

`tests/qml/` tests QML on its own with Qt Quick Test (`tst_qml`): the
build copies the QML under test beside stand-ins for its C++ types
(`tests/qml/stubs`), and each `tst_*.qml` runs twice, with Tab reaching
only text fields and lists (macOS's default) and with it reaching all
controls (Linux). `tst_preferences.qml` covers the Preferences dialog
from the keyboard. Add a file the tests need to the copy list in
`CMakeLists.txt`.

CI (`.github/workflows/ci.yml`) runs rustfmt and clippy, then builds and
tests on Fedora under Xvfb with software OpenGL: `cargo test`, qmllint
(errors only), the translation files' strings (see Translations), CTest,
a generated stress file and `compare-samples.sh --check`. It also builds
and tests on macOS (Metal) on every pull request and push to `main`, and
weekly; Windows has its own workflow (`windows.yml`).

## Checking against Mischief

```sh
target/wascawy-build/wascawy.app/Contents/MacOS/wascawy --export in.art out.png 1920x1320
apps/wascawy/compare-samples.sh           # testdata/ and samples/
apps/wascawy/compare-samples.sh --check   # fail if a PSNR drops 0.5 dB (PSNR_TOLERANCE) below the table
```

`--export` renders the document's saved view headlessly. On macOS (Metal),
2026-12-02: all samples match Mischief's exports as closely as the CPU
reference does (brushes 51.6 dB, shapes 80.3 dB, layers, merge, cut/paste,
zoomed and rotated views 46–78 dB). Not drawn yet: placed images and paper
textures.

## Live-reloading the panels

For UI work, run the app with the panel QML loaded from the source tree:

```
WASCAWY_QML_DIR=apps/wascawy target/wascawy-build/wascawy.app/Contents/MacOS/wascawy
```

Saving any `.qml` or `.js` file in `apps/wascawy` reloads the panels
(`Panels.qml` and everything it uses) in about a second; the canvas and
the open drawing stay as they are. Panel positions and expanded/collapsed
state reset on reload. `Main.qml`, C++ and Rust changes still need a
rebuild. Without the variable the app uses its built-in QML as usual.

## Later

- Dark panels: follow the desktop's light/dark setting in the panels too,
  not just the menus. The panels use fixed light colours from `theme.js`
  (Mischief's panels are always light); a dark set chosen from the system
  colour scheme (`Qt.styleHints.colorScheme`) would match the menus,
  which already follow it on Linux (Fusion style).
- Global menus (maybe): Plasma's Global Menu widget could show the menus
  at the top of the screen instead of the menu button. `Qt.labs.platform`'s
  MenuBar exports to a D-Bus global menu when one is running, but its items
  register their own shortcuts, which would clash with the window-level
  Actions (ambiguous shortcuts fire neither). Needs testing on Plasma.
- A drill-down menu for phones (a submenu slides in over the menu with a
  back arrow, as GTK's popover menus do), if Qt's non-cascading submenus
  feel clumsy there.
