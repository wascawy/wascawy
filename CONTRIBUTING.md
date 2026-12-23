# Contributing to Wascawy

Thanks for your interest! Wascawy is a personal project in alpha, looked
after in spare time, so replies can take a while. Bug reports, `.art`
files that don't open or look wrong, and small, focused pull requests
are all welcome.

## Reporting a problem

Open an [issue](https://github.com/wascawy/wascawy/issues/new/choose)
and say which version (Help ▸ About) and platform you're on, what you
did and what happened. If a drawing opens or looks wrong, attach the
`.art` file if you're happy to share it, ideally with Mischief's export
of the same drawing for comparison.

Security problems: please don't open an issue; see
[SECURITY.md](SECURITY.md).

## Pull requests

- For anything larger than a fix, open an issue first so we can agree
  on the approach before you spend time on it.
- Fork the repo, branch off `main`, and open a pull request against
  `main`. Keep each pull request to one change.
- Pull requests from first-time contributors need approval before CI
  runs on them; that's normal.
- CI must pass: rustfmt, clippy, and the builds and tests on Linux,
  macOS and Windows.

### Licence

Wascawy is licensed under the [Mozilla Public License 2.0](LICENSE).
By opening a pull request you agree that your contribution is licensed
under the MPL-2.0 too. New source files start with the MPL's notice, as
the existing ones do:

```
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
```

### Mischief's code and assets

Wascawy works like Mischief but uses none of its code or assets. Please
keep it that way:

- Don't contribute anything taken from Mischief: code, decompiled code,
  shaders, icons, paper textures, sample files or other artwork.
- `docs/re-notes.md` describes Mischief's behaviour in our own words.
  Add findings there the same way; never paste decompiled code.
- Test drawings in `testdata/` must be your own, and must not contain
  Mischief's artwork (for example its paper textures, which `.art`
  files can embed).

## Building and testing

Build steps and platform notes are in
[`apps/wascawy/README.md`](apps/wascawy/README.md). In short, with Qt
6.12 and a Rust toolchain:

```
cmake -S apps/wascawy -B target/wascawy-build -DCMAKE_BUILD_TYPE=Release
cmake --build target/wascawy-build
cargo test && cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --all --check
ctest --test-dir target/wascawy-build --output-on-failure
```

If your change touches `Cargo.lock` (a new or updated crate), run
`python3 packaging/flatpak/cargo-sources.py` and commit the
`cargo-sources.json` it writes: the Flatpak builds offline from it, and
CI checks it matches. That includes Dependabot's security updates.

If you change the renderer, also run `apps/wascawy/compare-samples.sh
--check`: drawing must stay identical to a full redraw and as close as
before to Mischief's exports.
