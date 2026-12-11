#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

"""Writes LICENCES.txt: Wascawy's licence and those of everything built
into it, which every download must carry (Help > Licences shows it). The
app's CMake build runs it; by hand:

    python3 packaging/licences.py --out LICENCES.txt --app-version 0.1.0 \\
        --qt-version 6.12.1 --qt-sbom-dir ~/Qt/6.12.1/macos/sbom

- Rust crates: those wascawy-ffi uses at run time (not build scripts or
  proc macros), from `cargo metadata`, with the licence files each crate
  ships.
- Qt: its licence (LGPL-3.0, which builds on the GPL-3.0) and the
  third-party code inside the Qt modules Wascawy bundles, from the SBOMs
  that official Qt builds install (<prefix>/sbom). Without them (Homebrew
  or a Flatpak runtime, which ship their own notices) only Qt's licence is
  listed, unless --require-qt-sbom makes that an error, as release builds
  do.
- Licence texts the SBOMs and crates name but don't include come from
  packaging/licences/<SPDX id>.txt; a missing one is an error.
"""

import argparse
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
TEXTS = REPO / "packaging" / "licences"
# The Qt repositories whose libraries and plugins Wascawy bundles
# (qtshadertools only builds the shaders).
QT_REPOS = ["qtbase", "qtdeclarative", "qtsvg"]
LICENCE_FILE = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense)", re.IGNORECASE)
RULE = "=" * 78


def spdx_ids(expression):
    """The licence ids in an SPDX expression, without AND/OR/WITH."""
    words = re.findall(r"[A-Za-z0-9.+-]+", expression or "")
    return [w for w in words if w not in ("AND", "OR", "WITH")]


def standard_text(spdx_id, missing):
    path = TEXTS / f"{spdx_id}.txt"
    if path.exists():
        return path.read_text(encoding="utf-8")
    missing.add(spdx_id)
    return ""


def rust_crates(cargo, crate, target):
    """(name, version, licence expression, repository, [(file, text)]) for
    each crate `crate` uses at run time, sorted by name."""
    cmd = [cargo, "metadata", "--format-version", "1", "--locked", "--manifest-path", str(REPO / "Cargo.toml")]
    if target:
        cmd += ["--filter-platform", target]
    meta = json.loads(subprocess.run(cmd, check=True, capture_output=True, text=True).stdout)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = next(p["id"] for p in meta["packages"] if p["name"] == crate and p["source"] is None)
    seen, stack = set(), [root]
    while stack:
        for dep in nodes[stack.pop()]["deps"]:
            pkg = packages[dep["pkg"]]
            # Normal dependencies only; proc macros run in the compiler.
            if not any(k["kind"] is None for k in dep["dep_kinds"]):
                continue
            if any("proc-macro" in t["kind"] for t in pkg["targets"]):
                continue
            if dep["pkg"] not in seen:
                seen.add(dep["pkg"])
                stack.append(dep["pkg"])
    crates = []
    for pid in seen:
        p = packages[pid]
        if p["source"] is None:
            continue  # the workspace's own crates, under Wascawy's licence
        folder = Path(p["manifest_path"]).parent
        files = sorted(f for f in folder.iterdir() if f.is_file() and LICENCE_FILE.match(f.name))
        for sub in ("LICENSES", "licenses"):
            if (folder / sub).is_dir():
                files += sorted(f for f in (folder / sub).iterdir() if f.is_file())
        texts = [(f.name, f.read_text(encoding="utf-8", errors="replace")) for f in files]
        crates.append((p["name"], p["version"], p.get("license") or "", p.get("repository") or "", texts))
    return sorted(crates, key=lambda c: (c[0], c[1]))


def field(comment, name):
    m = re.search(rf"^\s*{name}: (.*)$", comment or "", re.MULTILINE)
    return m.group(1).strip() if m else ""


def qt_third_party(sbom_dir, qt_version, repos):
    """Third-party components inside the runtime parts (lib/, plugins/,
    qml/) of `repos`, and the texts of the LicenseRef- licences they use."""
    components, refs = {}, {}
    for repo in repos:
        path = Path(sbom_dir) / f"{repo}-{qt_version}.spdx.json"
        doc = json.loads(path.read_text(encoding="utf-8"))
        for info in doc.get("hasExtractedLicensingInfos", []):
            refs[info["licenseId"]] = info["extractedText"]
        packages = {p["SPDXID"]: p for p in doc["packages"]}
        files = {f["SPDXID"]: f["fileName"] for f in doc.get("files", [])}
        depends = {}
        runtime = set()
        for r in doc["relationships"]:
            a, b, kind = r["spdxElementId"], r["relatedSpdxElement"], r["relationshipType"]
            if kind == "DEPENDS_ON":
                depends.setdefault(a, []).append(b)
            elif kind == "CONTAINS" and files.get(b, "").startswith(("./lib/", "./plugins/", "./qml/")):
                # Not CMake files, nor Qt Test (tests only).
                if not files[b].startswith("./lib/cmake/") and packages.get(a, {}).get("name") != "Test":
                    runtime.add(a)
        seen, stack = set(runtime), list(runtime)
        while stack:
            for b in depends.get(stack.pop(), []):
                # Platform*: Qt's internal CMake build settings, not code.
                if b in packages and b not in seen and not packages[b]["name"].startswith("Platform"):
                    seen.add(b)
                    stack.append(b)
        for pid in seen:
            p = packages[pid]
            comment = p.get("comment", "")
            if "qt_attribution.json" not in comment:
                continue
            name = field(comment, "Name") or p["name"]
            licence = p.get("licenseConcluded", "NOASSERTION")
            if licence == "NOASSERTION":
                licence = p.get("licenseDeclared", "NOASSERTION")
            version = p.get("versionInfo", "")
            version = "" if version in ("unknown", "NOASSERTION") else version
            key = (name, version, licence)
            components[key] = {
                "name": name,
                "version": version,
                "licence": licence,
                "copyright": p.get("copyrightText", "") if p.get("copyrightText") != "NOASSERTION" else "",
                "usage": field(comment, "Qt usage"),
                "url": p.get("homepage", "") if p.get("homepage") not in (None, "NONE", "NOASSERTION") else "",
            }
    return sorted(components.values(), key=lambda c: c["name"].lower()), refs


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", required=True)
    ap.add_argument("--app-version", required=True)
    ap.add_argument("--qt-version", required=True)
    ap.add_argument("--qt-sbom-dir", default="")
    ap.add_argument("--require-qt-sbom", action="store_true")
    ap.add_argument("--cargo", default="cargo")
    ap.add_argument("--rust-target", default="", help="the target triple (default: the host's)")
    args = ap.parse_args()

    missing = set()
    out = []
    w = out.append

    w(f"Wascawy {args.app_version}: licences\n")
    w("Wascawy is free software under the Mozilla Public License 2.0 (its text is")
    w("in section 5). It is built with the software listed below, under their")
    w("own licences. Mischief is a product of Made With Mischief, Inc.; Wascawy")
    w("is not affiliated with it and uses none of its code or assets.\n")
    w("  1. Qt")
    w("  2. Rust crates")
    w("  3. Other parts: mischief-re, Roboto")
    w("  4. Licence texts")
    w("  5. Mozilla Public License 2.0 (Wascawy)\n")

    # ---- 1. Qt
    w(f"{RULE}\n1. Qt {args.qt_version}\n{RULE}\n")
    w("Qt is copyright The Qt Company Ltd. and other contributors. Wascawy uses")
    w("it under the GNU Lesser General Public License v3 (LGPL-3.0), which adds")
    w("permissions to the GNU General Public License v3 (GPL-3.0); both texts")
    w("are in section 4.\n")
    needed = {"LGPL-3.0-only", "GPL-3.0-only"}
    refs = {}
    sbom = Path(args.qt_sbom_dir) if args.qt_sbom_dir else None
    have_sbom = sbom is not None and all((sbom / f"{r}-{args.qt_version}.spdx.json").exists() for r in QT_REPOS)
    if have_sbom:
        w("The Qt libraries in this build are Qt's own, unmodified and linked")
        w("dynamically: you may replace them with your own build. The source for")
        w("this version is at")
        w(f"https://download.qt.io/official_releases/qt/{'.'.join(args.qt_version.split('.')[:2])}/{args.qt_version}/single/\n")
        components, refs = qt_third_party(sbom, args.qt_version, QT_REPOS)
        w("Qt includes the following third-party components (from the software")
        w("bills of materials of Qt's own build); their licence texts are in")
        w("section 4.\n")
        for c in components:
            w(f"- {c['name']}" + (f" {c['version']}" if c["version"] else ""))
            w(f"  Licence: {c['licence']}")
            if c["usage"]:
                w(f"  Qt usage: {c['usage']}")
            if c["copyright"]:
                for line in c["copyright"].strip().splitlines():
                    w(f"  {line.strip()}")
            w("")
            needed.update(spdx_ids(c["licence"]))
    elif args.require_qt_sbom:
        sys.exit(f"licences.py: no Qt SBOMs for {', '.join(QT_REPOS)} {args.qt_version} in '{args.qt_sbom_dir}'")
    else:
        w("This build uses the Qt of the system or of its runtime (a Flatpak's,")
        w("for example), which comes with its own notices for Qt and the")
        w("third-party components inside it. They are also listed at")
        w("https://doc.qt.io/qt-6/licenses-used-in-qt.html\n")

    # ---- 2. Rust crates
    w(f"{RULE}\n2. Rust crates\n{RULE}\n")
    w("Wascawy's engine is written in Rust and includes these crates. The")
    w("licence files each crate ships follow its entry (repeated ones are")
    w("printed once, the first time).\n")
    crates = rust_crates(args.cargo, "wascawy-ffi", args.rust_target)
    printed = {}
    for name, version, licence, repository, texts in crates:
        w(f"{'-' * 78}\n{name} {version}")
        w(f"Licence: {licence}")
        if repository:
            w(f"Source: {repository}")
        if not texts:
            # No licence file in the package: the standard texts apply.
            for i in spdx_ids(licence):
                needed.add(i)
            w(f"(No licence file in the crate; the standard texts are in section 4.)\n")
            continue
        w("")
        for fname, text in texts:
            digest = hashlib.sha256(text.strip().encode()).hexdigest()
            if digest in printed:
                w(f"{fname}: the same text as in {printed[digest]}.\n")
                continue
            printed[digest] = f"{name} {version} ({fname})"
            w(f"--- {fname}\n")
            w(text.rstrip() + "\n")

    # ---- 3. Other parts
    w(f"{RULE}\n3. Other parts\n{RULE}\n")
    w("mischief-re (https://github.com/m1el/mischief-re): Wascawy's .art")
    w("decompressor and file layout are ported from its artparser.py, under")
    w("the MIT licence:\n")
    notice = (REPO / "crates" / "art-format" / "NOTICE.md").read_text(encoding="utf-8")
    mit = re.search(r"```\n(MIT License.*?)```", notice, re.DOTALL)
    if not mit:
        sys.exit("licences.py: no MIT licence block in crates/art-format/NOTICE.md")
    w(mit.group(1).rstrip() + "\n")
    w("Roboto (https://github.com/googlefonts/roboto-2), the panels' typeface:")
    w("Copyright 2011 Google Inc. All Rights Reserved. Under the Apache License")
    w("2.0:\n")
    w((REPO / "apps" / "wascawy" / "fonts" / "LICENSE-Roboto.txt").read_text(encoding="utf-8").rstrip() + "\n")

    # ---- 4. Licence texts
    w(f"{RULE}\n4. Licence texts\n{RULE}\n")
    for spdx_id in sorted(needed):
        if spdx_id.startswith("LicenseRef-"):
            text = refs.get(spdx_id)
            if text is None:
                missing.add(spdx_id)
                continue
        else:
            text = standard_text(spdx_id, missing)
        w(f"{'-' * 78}\n{spdx_id}\n{'-' * 78}\n")
        w(text.rstrip() + "\n")

    # ---- 5. Wascawy's own licence
    w(f"{RULE}\n5. Mozilla Public License 2.0 (Wascawy)\n{RULE}\n")
    w((REPO / "LICENSE").read_text(encoding="utf-8").rstrip())

    if missing:
        sys.exit("licences.py: no text for " + ", ".join(sorted(missing))
                 + f": add packaging/licences/<id>.txt (from https://github.com/spdx/license-list-data/tree/main/text)")
    Path(args.out).write_text("\n".join(out) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
