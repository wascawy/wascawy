# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

"""Checks which menu items macOS would move into the application menu.

Qt Quick's menus can't set a menu role, so Qt picks it from the item's text
(detectMenuRole in Qt's qcocoamenuitem.mm): About, Preferences and Quit by
their first (or, for About, last) word, Cut, Copy and Paste by the whole
text, in English or as the words are translated in the QCocoaMenuItem
context (translations.cpp lists them). For the source strings and each
translation, About Wascawy, Preferences… and Quit must get their roles,
and no other menu item may get one.

    check-menu-roles.py Main.qml i18n/wascawy_en_AU.ts ...
"""

import re
import sys
import xml.etree.ElementTree as ET

# Qt's order and rules: (role, [(how, word)]).
ROLES = [
    ("About", [("starts-or-ends", "About")]),
    ("Preferences", [("starts", w) for w in ("Config", "Preference", "Options", "Setting", "Setup")]),
    ("Quit", [("starts", "Quit"), ("starts", "Exit")]),
    ("Cut", [("exactly", "Cut")]),
    ("Copy", [("exactly", "Copy")]),
    ("Paste", [("exactly", "Paste")]),
    ("Select All", [("exactly", "Select All")]),
]
# The items that should get a role; Cut, Copy and Paste may (the native
# Edit menu roles) or may not.
EXPECTED = {"About Wascawy": {"About"}, "Preferences…": {"Preferences"}, "Quit": {"Quit"},
            "Cut": {"Cut", None}, "Copy": {"Copy", None}, "Paste": {"Paste", None}}
MAIN_ROLE_WORDS = ("About", "Preference", "Quit")


def menu_strings(qml_path):
    """The qsTr texts and titles of Main.qml's Actions, menu items and menus."""
    text = open(qml_path, encoding="utf-8").read()
    found = set()
    for m in re.finditer(r"\b(Action|SystemMenuItem|SystemMenu)\s*\{", text):
        depth, i = 1, m.end()
        start = i
        while depth and i < len(text):
            depth += {"{": 1, "}": -1}.get(text[i], 0)
            i += 1
        body = text[start:i - 1]
        # Only the block's own properties: drop nested blocks.
        while True:
            nested = re.sub(r"\{[^{}]*\}", "", body)
            if nested == body:
                break
            body = nested
        for prop in re.finditer(r"\b(text|title):([^\n;]*)", body):
            found.update(re.findall(r'qsTr\("((?:[^"\\]|\\.)*)"\)', prop.group(2)))
    return found


def role_of(caption, words):
    """Qt's detectMenuRole: `words` maps each English word to its translations."""
    c = caption.replace("&", "").lower()
    for role, rules in ROLES:
        for how, word in rules:
            for w in [word] + words.get(word, []):
                w = w.lower()
                if (how == "exactly" and c == w) or (how in ("starts", "starts-or-ends") and c.startswith(w)) \
                        or (how == "starts-or-ends" and c.endswith(w)):
                    return role
    return None


def check(label, captions, words):
    """`captions` maps each menu string to the text shown."""
    errors = []
    for source, shown in sorted(captions.items()):
        role = role_of(shown, words)
        if role not in EXPECTED.get(source, {None}):
            want = " or ".join(sorted(r or "no role" for r in EXPECTED.get(source, {None})))
            errors.append(f"{label}: menu item {shown!r} ({source!r}) gets role {role or 'none'}, should get {want}")
    return errors


def translations(ts_path):
    """{(context, source): translation} of the finished translations."""
    out = {}
    for context in ET.parse(ts_path).getroot().iter("context"):
        name = context.findtext("name")
        for message in context.iter("message"):
            t = message.find("translation")
            if t is None or t.get("type") in ("unfinished", "vanished", "obsolete") or not (t.text or "").strip():
                continue
            out[(name, message.findtext("source"))] = t.text
    return out


def main():
    qml, ts_files = sys.argv[1], sys.argv[2:]
    menus = menu_strings(qml)
    missing = [s for s in ("About Wascawy", "Preferences…", "Quit") if s not in menus]
    if missing:
        sys.exit(f"{qml}: menu items not found: {missing}")
    errors = check("source", {s: s for s in menus}, {})
    for ts in ts_files:
        tr = translations(ts)
        shown = {s: tr.get(("Main", s), s) for s in menus}
        words = {w: [t] for (ctx, w), t in tr.items() if ctx == "QCocoaMenuItem"}
        if any(shown[s] != s for s in menus):
            # The main roles' words must come from this translation, not
            # from Qt's (which this can't see).
            errors += [f"{ts}: translates the menus but not the menu role word {w!r} (QCocoaMenuItem)"
                       for w in MAIN_ROLE_WORDS if w not in words]
        errors += check(ts, shown, words)
    for e in errors:
        print(e)
    print(f"{len(menus)} menu items, {len(ts_files)} translations: {'ok' if not errors else f'{len(errors)} problems'}")
    sys.exit(1 if errors else 0)


if __name__ == "__main__":
    main()
