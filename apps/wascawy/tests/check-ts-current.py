# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

"""Checks that the committed translation files list the UI's strings.

CI copies i18n/ aside, runs lupdate (the update_translations target) and
compares: a string added, changed or removed in the code but not in the
.ts files fails. Only the strings count (context, text, comment, plural),
not the XML's layout, which differs between lupdate versions.

    check-ts-current.py <i18n before> <i18n after>
"""

import pathlib
import sys
import xml.etree.ElementTree as ET


def strings(ts):
    out = set()
    for context in ET.parse(ts).getroot().iter("context"):
        name = context.findtext("name")
        for m in context.iter("message"):
            t = m.find("translation")
            if t is not None and t.get("type") in ("vanished", "obsolete"):
                continue
            out.add((name, m.findtext("source"), m.findtext("comment") or "", m.findtext("extracomment") or "",
                     m.get("numerus") == "yes"))
    return out


def main():
    before, after = map(pathlib.Path, sys.argv[1:3])
    problems = []
    names = sorted({p.name for p in before.glob("*.ts")} | {p.name for p in after.glob("*.ts")})
    for name in names:
        if not (before / name).exists() or not (after / name).exists():
            problems.append(f"{name}: only {'after' if (after / name).exists() else 'before'} lupdate")
            continue
        old, new = strings(before / name), strings(after / name)
        problems += [f"{name}: new in the code: {s[0]}: {s[1]!r}" for s in sorted(new - old)]
        problems += [f"{name}: gone from the code: {s[0]}: {s[1]!r}" for s in sorted(old - new)]
    for p in problems:
        print(p)
    if problems:
        print("The .ts files are out of date: run\n"
              "  cmake --build <build dir> --target update_translations\n"
              "and commit apps/wascawy/i18n.")
        sys.exit(1)
    print(f"{len(names)} translation files up to date")


if __name__ == "__main__":
    main()
