# Flatpak

`io.github.wascawy.Wascawy.yml` builds the working tree into a Flatpak on
the KDE runtime (Qt 6.11). It builds offline, as flatpak-builder
requires:

- Rust crates come from `cargo-sources.json`, generated from `Cargo.lock`
  by `cargo-sources.py`. Run it after any change to `Cargo.lock`; CI
  fails when the two disagree.
- Corrosion, which CMake normally fetches, is a git source in the
  manifest (keep its tag in step with `apps/wascawy/CMakeLists.txt`).
- `cxxbridge`, which Corrosion would otherwise `cargo install`, is built
  first from the vendored crates.

The app's `cmake --install` already puts the desktop file, icons, MIME
type and AppStream metainfo in place; Flatpak exports them.

## Build a bundle

On Linux, from the repo root (installing the runtime and building write
to `~/.local/share/flatpak` and the repo folder):

```
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user flathub org.kde.Sdk//6.11 org.kde.Platform//6.11 \
    org.freedesktop.Sdk.Extension.rust-stable//25.08 org.flatpak.Builder
flatpak run org.flatpak.Builder --user --force-clean --repo=repo build-dir \
    packaging/flatpak/io.github.wascawy.Wascawy.yml
flatpak build-bundle repo wascawy.flatpak io.github.wascawy.Wascawy \
    --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo
```

CI builds the same bundle (`.github/workflows/flatpak.yml`) and uploads
it as a workflow artifact.

## Install and check

```
flatpak install --user wascawy.flatpak
flatpak run io.github.wascawy.Wascawy
```

- GPU: `flatpak run --command=wascawy io.github.wascawy.Wascawy
  --benchmark file.art` prints the GPU name; `llvmpipe` means software
  rendering.
- The dock shows the app's icon, and double-clicking an `.art` file
  opens it (the desktop file and MIME type are exported on install).
- Settings live in `~/.var/app/io.github.wascawy.Wascawy/config/Wascawy/`.

## Lint

```
flatpak run --command=appstreamcli org.flatpak.Builder validate apps/wascawy/io.github.wascawy.Wascawy.metainfo.xml
flatpak run --command=flatpak-builder-lint org.flatpak.Builder manifest packaging/flatpak/io.github.wascawy.Wascawy.yml
flatpak run --command=flatpak-builder-lint org.flatpak.Builder repo repo
```

## Flathub (later)

Needs the repo public: replace the `dir` source with a `git` source
(tag + commit), drop `skip`, and open a PR to `flathub/flathub`.
`io.github.wascawy` gets the verified badge by proving ownership of the
GitHub org.
