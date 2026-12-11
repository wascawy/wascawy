#!/bin/sh
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

# Builds the macOS release: a universal (arm64 + x86_64) Wascawy.app with
# Qt bundled, a .dmg to drag it to Applications, and a .pkg (the form the
# Mac App Store takes). Output goes to target/mac-release/dist.
#
#   sh apps/wascawy/mac-package.sh [--sandbox]
#
# --sandbox signs with the App Sandbox entitlements (the Mac App Store's),
# to try the app sandboxed.
#
# Needs Qt's own macOS build (Homebrew's is arm64-only and built for the
# running macOS) and rustup with the aarch64- and x86_64-apple-darwin
# targets. Signing is ad hoc unless these are set:
#   MAC_SIGN_IDENTITY       e.g. "Developer ID Application: Name (TEAMID)"
#   MAC_INSTALLER_IDENTITY  e.g. "Developer ID Installer: Name (TEAMID)"
#   NOTARY_PROFILE          a notarytool keychain profile; notarises and
#                           staples the .dmg (and the .pkg, if signed)
#   NOTARY_KEY, NOTARY_KEY_ID, NOTARY_ISSUER
#                           instead of a profile: an App Store Connect API
#                           key (.p8 path), its ID and issuer ID (for CI)
# See README.md, "macOS packages".

set -eu

repo=$(cd "$(dirname "$0")/../.." && pwd)
app_src=$repo/apps/wascawy
build=${BUILD_DIR:-$repo/target/mac-release}
qt=${QT_MAC:-$HOME/Qt/6.12.1/macos}
archs=${MAC_ARCHS:-arm64 x86_64}
# Qt 6.12's own minimum.
export MACOSX_DEPLOYMENT_TARGET=${MACOSX_DEPLOYMENT_TARGET:-14.4}
identity=${MAC_SIGN_IDENTITY:--}
installer_identity=${MAC_INSTALLER_IDENTITY:-}
notary_profile=${NOTARY_PROFILE:-}
notary_key=${NOTARY_KEY:-}

entitlements=$app_src/macos/Wascawy.entitlements
for arg in "$@"; do
    case $arg in
    --sandbox) entitlements=$app_src/macos/Wascawy-sandbox.entitlements ;;
    *)
        echo "usage: $0 [--sandbox]" >&2
        exit 2
        ;;
    esac
done

fail() {
    echo "$*" >&2
    exit 1
}

[ -x "$qt/bin/qt-cmake" ] || fail "No Qt at $qt (set QT_MAC). Install it with: aqt install-qt mac desktop 6.12.1 clang_64 -m qtshadertools -O ~/Qt"
command -v rustup >/dev/null || fail "rustup not found on PATH"
rust_target() {
    case $1 in
    arm64) echo aarch64-apple-darwin ;;
    x86_64) echo x86_64-apple-darwin ;;
    *) fail "unknown architecture $1" ;;
    esac
}
for arch in $archs; do
    target=$(rust_target "$arch")
    rustup target list --installed | grep -qx "$target" || fail "Run: rustup target add $target"
done

# One build per architecture (Corrosion builds the Rust library for one
# target only); their executables are merged with lipo below.
for arch in $archs; do
    "$qt/bin/qt-cmake" -S "$app_src" -B "$build/$arch" -G Ninja \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_OSX_ARCHITECTURES="$arch" \
        -DCMAKE_OSX_DEPLOYMENT_TARGET="$MACOSX_DEPLOYMENT_TARGET" \
        -DWASCAWY_TESTS=OFF \
        -DWASCAWY_REQUIRE_QT_SBOM=ON \
        -DRust_CARGO_TARGET="$(rust_target "$arch")" \
        -DRust_COMPILER="$(rustup which rustc)" \
        -DRust_CARGO="$(rustup which cargo)"
    cmake --build "$build/$arch"
done
set -- $archs
first=$1

# A fresh copy each time: macdeployqt adds to a bundle, never removes.
dist=$build/dist
app=$dist/Wascawy.app
# (Twice: a Finder window on the folder can write .DS_Store back mid-delete.)
rm -rf "$dist" 2>/dev/null || { sleep 1; rm -rf "$dist"; }
mkdir -p "$dist"
cp -R "$build/$first/wascawy.app" "$app"
exe=Contents/MacOS/wascawy
binaries=
for arch in $archs; do
    binaries="$binaries $build/$arch/wascawy.app/$exe"
done
# shellcheck disable=SC2086 # one path per architecture
lipo -create $binaries -output "$app/$exe"
version=$(/usr/libexec/PlistBuddy -c "Print CFBundleShortVersionString" "$app/Contents/Info.plist")

# Qt's frameworks, plugins and QML modules; -appstore-compliant leaves out
# plugins that use private Apple APIs. It signs everything it copies; the
# app itself is signed again below with its entitlements.
# The hardened runtime (needed for notarisation) only loads frameworks
# signed by the same team, so ad hoc signatures, which have no team, go
# without it.
if [ "$identity" = "-" ]; then
    hardened=
    runtime=
else
    hardened=-hardened-runtime
    runtime="--options runtime --timestamp"
fi
# shellcheck disable=SC2086 # empty or one option
"$qt/bin/macdeployqt" "$app" -qmldir="$app_src" -appstore-compliant \
    -codesign="$identity" $hardened
# shellcheck disable=SC2086
codesign --force $runtime --entitlements "$entitlements" --sign "$identity" "$app"
codesign --verify --strict --deep "$app"

# The .dmg: the app and a link to Applications to drag it onto.
stage=$build/dmg-stage
rm -rf "$stage"
mkdir -p "$stage"
cp -R "$app" "$stage/"
# The licences, readable without opening the app.
cp "$app/Contents/Resources/LICENCES.txt" "$stage/Licences.txt"
ln -s /Applications "$stage/Applications"
dmg=$dist/Wascawy-$version.dmg
hdiutil create -quiet -volname Wascawy -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$dmg"
rm -rf "$stage"
if [ "$identity" != "-" ]; then
    codesign --sign "$identity" --timestamp "$dmg"
fi

# The .pkg, installing into /Applications.
pkg=$dist/Wascawy-$version.pkg
if [ -n "$installer_identity" ]; then
    productbuild --quiet --component "$app" /Applications --sign "$installer_identity" "$pkg"
else
    productbuild --quiet --component "$app" /Applications "$pkg"
fi

if [ -n "$notary_key" ]; then
    set -- --key "$notary_key" --key-id "${NOTARY_KEY_ID:?NOTARY_KEY_ID not set}" --issuer "${NOTARY_ISSUER:?NOTARY_ISSUER not set}"
elif [ -n "$notary_profile" ]; then
    set -- --keychain-profile "$notary_profile"
else
    set --
fi
if [ $# -gt 0 ]; then
    [ "$identity" != "-" ] || fail "Notarising needs MAC_SIGN_IDENTITY"
    # An unsigned .pkg can't be notarised.
    notarise=$dmg
    [ -n "$installer_identity" ] && notarise="$dmg $pkg"
    for f in $notarise; do
        xcrun notarytool submit "$f" "$@" --wait
        xcrun stapler staple "$f"
    done
fi

echo "Built in $dist:"
ls -lh "$dist" | sed 1d
[ "$identity" = "-" ] && echo "(Signed ad hoc: fine on this Mac; Gatekeeper warns elsewhere.)"
exit 0
