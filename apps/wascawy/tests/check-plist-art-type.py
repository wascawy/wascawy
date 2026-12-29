# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

"""Checks that the macOS and iOS Info.plists declare the .art file type,
the same way.

Without the declaration iPadOS's save picker doesn't know .art is the
file's extension, and saving as "drawing.art" makes drawing.art.art (#26).
The macOS document type names the same type identifier, so it is checked
too.

    check-plist-art-type.py Info.plist.in ios/Info.plist.in
"""

import plistlib
import sys

ART_TYPE = "io.github.wascawy.mischief-art"


def art_declaration(path):
    """The plist's imported type declaration for .art, or an error."""
    with open(path, "rb") as f:
        plist = plistlib.load(f)
    found = [d for d in plist.get("UTImportedTypeDeclarations", [])
             if d.get("UTTypeIdentifier") == ART_TYPE]
    if len(found) != 1:
        return None, f"{path}: {len(found)} declarations of {ART_TYPE}, not 1"
    extensions = found[0].get("UTTypeTagSpecification", {}).get("public.filename-extension", [])
    if extensions != ["art"]:
        return None, f"{path}: {ART_TYPE} has extensions {extensions}, not ['art']"
    return found[0], None


def main(macos_path, ios_path):
    errors = []
    declarations = []
    for path in (macos_path, ios_path):
        declaration, error = art_declaration(path)
        declarations.append(declaration)
        if error:
            errors.append(error)
    if not errors and declarations[0] != declarations[1]:
        errors.append(f"{ios_path}: {ART_TYPE} differs from {macos_path}'s")

    with open(macos_path, "rb") as f:
        doc_types = plistlib.load(f).get("CFBundleDocumentTypes", [])
    if not any(ART_TYPE in d.get("LSItemContentTypes", []) for d in doc_types):
        errors.append(f"{macos_path}: no document type for {ART_TYPE}")

    for error in errors:
        print(error, file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1], sys.argv[2]))
