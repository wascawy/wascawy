#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

"""Write cargo-sources.json, the crates.io crates in Cargo.lock as
flatpak-builder sources, so the Flatpak builds without network.

Run it after changing Cargo.lock:

    python3 packaging/flatpak/cargo-sources.py

Each crate is downloaded into cargo/vendor/<name>-<version> and a
cargo/config.toml points crates.io at that folder; the manifest sets
CARGO_HOME to cargo/. This does what flatpak-cargo-generator
(flatpak-builder-tools) does for registry crates, without its
dependencies; git dependencies aren't supported (there are none).
"""

import json
import pathlib
import sys
import tomllib

HERE = pathlib.Path(__file__).resolve().parent
LOCK = HERE.parent.parent / "Cargo.lock"
OUT = HERE / "cargo-sources.json"
CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"

CARGO_CONFIG = """\
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "cargo/vendor"
"""


def main():
    lock = tomllib.loads(LOCK.read_text())
    sources = []
    for package in lock["package"]:
        source = package.get("source")
        if source is None:
            continue  # a workspace crate
        if source != CRATES_IO:
            sys.exit(f"{package['name']}: unsupported source {source}")
        name, version, checksum = package["name"], package["version"], package["checksum"]
        dest = f"cargo/vendor/{name}-{version}"
        sources.append({
            "type": "archive",
            "archive-type": "tar-gzip",
            "url": f"https://static.crates.io/crates/{name}/{name}-{version}.crate",
            "sha256": checksum,
            "dest": dest,
        })
        # Cargo checks vendored crates against this; an empty file list
        # skips the per-file check (the archive's sha256 covers it).
        sources.append({
            "type": "inline",
            "contents": json.dumps({"package": checksum, "files": {}}),
            "dest": dest,
            "dest-filename": ".cargo-checksum.json",
        })
    sources.append({
        "type": "inline",
        "contents": CARGO_CONFIG,
        "dest": "cargo",
        "dest-filename": "config.toml",
    })
    OUT.write_text(json.dumps(sources, indent=4) + "\n")
    print(f"{OUT.name}: {len(sources) // 2} crates")


if __name__ == "__main__":
    main()
