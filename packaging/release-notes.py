#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

"""Prints the release notes for a version as Markdown, from its <release>
entry in the AppStream metainfo (the changelog software centres show).

    python3 packaging/release-notes.py 0.1.0
    python3 packaging/release-notes.py --type 0.1.0

--type prints the entry's type instead: "stable", or "development" for
a pre-release (<release type="development">).

Fails if the metainfo has no entry for that version, or if it still has
bump-version.py's placeholder.
"""

import sys
import xml.etree.ElementTree as ET
from pathlib import Path

METAINFO = Path(__file__).resolve().parent.parent / "apps/wascawy/io.github.wascawy.Wascawy.metainfo.xml"


def text(el):
    return " ".join("".join(el.itertext()).split())


def main():
    args = sys.argv[1:]
    want_type = args[:1] == ["--type"]
    if want_type:
        args = args[1:]
    if len(args) != 1:
        sys.exit(f"usage: {sys.argv[0]} [--type] VERSION")
    version = args[0]
    root = ET.parse(METAINFO).getroot()
    release = root.find(f"releases/release[@version='{version}']")
    if release is None:
        sys.exit(f"{METAINFO.name} has no <release version=\"{version}\">")
    if want_type:
        print(release.get("type", "stable"))
        return
    lines = []
    description = release.find("description")
    for el in description if description is not None else []:
        if el.tag == "p":
            lines += [text(el), ""]
        elif el.tag in ("ul", "ol"):
            lines += [f"- {text(li)}" for li in el.findall("li")] + [""]
    if any("TODO" in line for line in lines):
        sys.exit(f"The {version} entry in {METAINFO.name} still says TODO: write what's new")
    date = release.get("date")
    if date:
        lines.append(f"Released {date}.")
    print("\n".join(lines).strip())


if __name__ == "__main__":
    main()
