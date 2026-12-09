#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

"""Starts a release: raises the version and adds its changelog entry.

    python3 packaging/bump-version.py patch|minor|major|X.Y.Z

Sets project(VERSION) in apps/wascawy/CMakeLists.txt and adds a
<release version="X.Y.Z" date="today"> entry, with a placeholder, at the
top of the AppStream metainfo's <releases>. Replace the placeholder with
what's new (it's the release notes and the software centres' changelog;
the release workflow refuses to build while it's there), then open a
"Release X.Y.Z" pull request. Merging it to main builds a draft release.
"""

import datetime
import re
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
CMAKE = REPO / "apps/wascawy/CMakeLists.txt"
METAINFO = REPO / "apps/wascawy/io.github.wascawy.Wascawy.metainfo.xml"
PROJECT = re.compile(r"^(project\(wascawy VERSION )(\d+)\.(\d+)\.(\d+)(\b.*)$", re.M)
PLACEHOLDER = "TODO: what's new in this version."


def main():
    if len(sys.argv) != 2:
        sys.exit(f"usage: {sys.argv[0]} patch|minor|major|X.Y.Z")
    cmake = CMAKE.read_text()
    m = PROJECT.search(cmake)
    if not m:
        sys.exit(f"No 'project(wascawy VERSION X.Y.Z' line in {CMAKE}")
    major, minor, patch = (int(v) for v in m.group(2, 3, 4))
    old = f"{major}.{minor}.{patch}"
    step = sys.argv[1]
    if step == "major":
        new = f"{major + 1}.0.0"
    elif step == "minor":
        new = f"{major}.{minor + 1}.0"
    elif step == "patch":
        new = f"{major}.{minor}.{patch + 1}"
    elif re.fullmatch(r"\d+\.\d+\.\d+", step):
        new = step
        if tuple(map(int, new.split("."))) <= (major, minor, patch):
            sys.exit(f"{new} isn't above the current version {old}")
    else:
        sys.exit(f"usage: {sys.argv[0]} patch|minor|major|X.Y.Z")

    metainfo = METAINFO.read_text()
    if f'<release version="{new}"' in metainfo:
        sys.exit(f"{METAINFO.name} already has a release {new}")
    if "<releases>" not in metainfo:
        sys.exit(f"No <releases> in {METAINFO.name}")
    today = datetime.date.today().isoformat()
    entry = (
        f'    <release version="{new}" date="{today}">\n'
        f"      <description>\n"
        f"        <p>{PLACEHOLDER}</p>\n"
        f"      </description>\n"
        f"    </release>\n"
    )
    metainfo = metainfo.replace("<releases>\n", "<releases>\n" + entry, 1)

    CMAKE.write_text(PROJECT.sub(lambda m: f"{m.group(1)}{new}{m.group(5)}", cmake, count=1))
    METAINFO.write_text(metainfo)
    print(f"{old} -> {new}")
    print(f"Now write what's new in {METAINFO.relative_to(REPO)} (replace the TODO),")
    print(f'then open a "Release {new}" pull request.')


if __name__ == "__main__":
    main()
