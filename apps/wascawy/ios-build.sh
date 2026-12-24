#!/bin/sh
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

# Builds the iPadOS app for the iPad simulator (default) or an iPad, and
# with --run installs and starts it; or with --testflight archives it for
# App Store Connect.
#
#   sh apps/wascawy/ios-build.sh [--device] [--run]
#   sh apps/wascawy/ios-build.sh --testflight [--upload]
#
# Simulator: --run uses the booted simulator, or boots IOS_SIMULATOR (a
# name or UDID; default "iPad Pro 11-inch (M5)").
# Device: needs WASCAWY_IOS_TEAM, the team ID of an Apple account signed
# into Xcode (Settings > Apple Accounts; a free personal team will do for
# your own iPad), and the iPad paired with Developer Mode on. --run
# installs on IOS_DEVICE (a UDID; default the iPad connected).
# TestFlight: needs WASCAWY_IOS_TEAM, a paid developer team, and the app
# in App Store Connect. --testflight archives a Release build and exports
# an App Store .ipa (Xcode signs it with Apple Distribution, making the
# certificate and profile the first time); --upload sends it to App Store
# Connect instead, as the Apple account signed into Xcode, or with an App
# Store Connect API key (ASC_KEY_PATH, ASC_KEY_ID, ASC_KEY_ISSUER; App
# Manager role or above). Uploads must come from main or a release tag:
# the build number counts a branch's own commits.
#
# Needs Xcode, Qt for iOS (ios and ios_simulator_arm64) and for macOS at
# the same version (QT_ROOT; after changing it, delete the build folder:
# CMake keeps the old Qt's minimum iOS version), and rustup with the aarch64-apple-ios and
# aarch64-apple-ios-sim targets. See README.md, "iPadOS".

set -eu

repo=$(cd "$(dirname "$0")/../.." && pwd)
qt_root=${QT_ROOT:-$HOME/Qt/6.12.1}
bundle_id=io.github.wascawy.Wascawy

device=0
run=0
testflight=0
upload=0
usage() {
    echo "usage: $0 [--device] [--run]" >&2
    echo "       $0 --testflight [--upload]" >&2
    exit 2
}
for arg in "$@"; do
    case $arg in
    --device) device=1 ;;
    --run) run=1 ;;
    --testflight) testflight=1 ;;
    --upload) upload=1 ;;
    *) usage ;;
    esac
done
[ $upload = 0 ] || [ $testflight = 1 ] || usage
[ $testflight = 0 ] || [ $run = 0 ] || usage
[ $testflight = 0 ] || device=1

fail() {
    echo "$*" >&2
    exit 1
}

if [ $device = 1 ]; then
    qt=${QT_IOS:-$qt_root/ios}
    sdk=iphoneos
    rust_target=aarch64-apple-ios
    if [ $testflight = 1 ]; then
        build=${BUILD_DIR:-$repo/target/ios-testflight}
    else
        build=${BUILD_DIR:-$repo/target/ios-device}
    fi
    [ -n "${WASCAWY_IOS_TEAM:-}" ] || fail "Set WASCAWY_IOS_TEAM to your Apple development team ID"
else
    qt=${QT_IOS:-$qt_root/ios_simulator_arm64}
    sdk=iphonesimulator
    rust_target=aarch64-apple-ios-sim
    build=${BUILD_DIR:-$repo/target/ios-sim}
fi
qt_host=${QT_HOST_PATH:-$qt_root/macos}

[ -x "$qt/bin/qt-cmake" ] || fail "No Qt for iOS at $qt"
[ -d "$qt_host/lib/cmake/Qt6" ] || fail "No host Qt at $qt_host (set QT_HOST_PATH)"
xcodebuild -version >/dev/null 2>&1 || fail "Needs Xcode (sudo xcode-select -s /Applications/Xcode.app)"
command -v rustup >/dev/null || fail "rustup not found on PATH"
rustup target list --installed | grep -qx $rust_target || fail "Run: rustup target add $rust_target"

# App Store Connect refuses a build number it has had, and a branch's
# number (its own commits) can run ahead of main's and use one up.
if [ $upload = 1 ]; then
    head=$(git -C "$repo" rev-parse HEAD)
    [ -z "$(git -C "$repo" status --porcelain)" ] || fail "Commit or set aside your changes before uploading"
    if ! git -C "$repo" describe --exact-match --tags HEAD >/dev/null 2>&1 &&
        ! git -C "$repo" rev-list --first-parent origin/main | grep -qx "$head"; then
        fail "Upload from main (fetched) or a release tag: HEAD isn't on origin/main's line"
    fi
fi

"$qt/bin/qt-cmake" -S "$repo/apps/wascawy" -B "$build" -G Xcode \
    -DQT_HOST_PATH="$qt_host" \
    -DCMAKE_OSX_SYSROOT=$sdk \
    -DCMAKE_OSX_ARCHITECTURES=arm64 \
    -DRust_CARGO_TARGET=$rust_target \
    -DRust_COMPILER="$(rustup which rustc)" \
    -DRust_CARGO="$(rustup which cargo)" \
    -DWASCAWY_IOS_TEAM="${WASCAWY_IOS_TEAM:-}"
if [ $testflight = 1 ]; then
    archive=$build/wascawy.xcarchive
    rm -rf "$archive"
    xcodebuild -project "$build/wascawy.xcodeproj" -scheme wascawy -configuration Release \
        -destination generic/platform=iOS -archivePath "$archive" -quiet \
        -allowProvisioningUpdates archive
    # Xcode writes the dSYM to CMake's build folder, which the archive
    # doesn't collect from: copy it in, for symbolicated crash reports.
    dsym=$build/Release-$sdk/wascawy.app.dSYM
    uuid() { dwarfdump --uuid "$1" | awk '{ print $2 }'; }
    [ -d "$dsym" ] && [ "$(uuid "$dsym")" = "$(uuid "$archive/Products/Applications/wascawy.app/wascawy")" ] ||
        fail "No dSYM matching the archived app at $dsym"
    mkdir -p "$archive/dSYMs"
    cp -R "$dsym" "$archive/dSYMs/"
    [ $upload = 1 ] && destination=upload || destination=export
    options=$build/ExportOptions.plist
    cat >"$options" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>method</key>
    <string>app-store-connect</string>
    <key>destination</key>
    <string>$destination</string>
    <key>teamID</key>
    <string>$WASCAWY_IOS_TEAM</string>
    <key>signingStyle</key>
    <string>automatic</string>
    <key>manageAppVersionAndBuildNumber</key>
    <false/>
    <key>uploadSymbols</key>
    <true/>
</dict>
</plist>
PLIST
    set --
    if [ -n "${ASC_KEY_PATH:-}" ]; then
        set -- -authenticationKeyPath "$ASC_KEY_PATH" \
            -authenticationKeyID "${ASC_KEY_ID:?Set ASC_KEY_ID}" \
            -authenticationKeyIssuerID "${ASC_KEY_ISSUER:?Set ASC_KEY_ISSUER}"
    fi
    rm -rf "$build/export"
    xcodebuild -exportArchive -archivePath "$archive" -exportOptionsPlist "$options" \
        -exportPath "$build/export" -allowProvisioningUpdates "$@"
    if [ $upload = 1 ]; then
        echo "Uploaded: App Store Connect processes it before TestFlight lists it."
    else
        echo "IPA: $build/export/wascawy.ipa (upload it with Transporter, or rerun with --upload)"
    fi
    exit 0
fi

# For a device, Xcode registers the iPad with the team as it builds (a
# free team's profile only covers registered devices).
if [ $device = 1 ]; then
    target=${IOS_DEVICE:-}
    if [ -z "$target" ]; then
        json=$build/devices.json
        xcrun devicectl list devices --quiet --json-output "$json" >/dev/null
        target=$(python3 -c '
import json, sys
# A paired iPad (not a simulator), preferring one already connected:
# devicectl connects to the others (Wi-Fi, a sleeping iPad) on demand.
ipads = [d for d in json.load(open(sys.argv[1]))["result"]["devices"]
         if d.get("hardwareProperties", {}).get("deviceType") == "iPad"
         and d.get("connectionProperties", {}).get("pairingState") == "paired"
         and d.get("connectionProperties", {}).get("transportType") != "sameMachine"]
ipads.sort(key=lambda d: d["connectionProperties"].get("tunnelState") != "connected")
if ipads:
    print(ipads[0]["hardwareProperties"]["udid"])
' "$json")
        [ -n "$target" ] || fail "No iPad found (xcrun devicectl list devices); set IOS_DEVICE to its UDID"
    fi
    # Through the scheme: a plain target build ignores the destination.
    xcodebuild -project "$build/wascawy.xcodeproj" -scheme wascawy -configuration Release \
        -destination "platform=iOS,id=$target" -quiet \
        -allowProvisioningUpdates -allowProvisioningDeviceRegistration build
else
    cmake --build "$build" --config Release -- -sdk $sdk -quiet
fi
app=$build/Release-$sdk/wascawy.app
echo "App: $app"

[ $run = 1 ] || exit 0
if [ $device = 1 ]; then
    xcrun devicectl device install app --device "$target" "$app"
    xcrun devicectl device process launch --device "$target" $bundle_id
else
    if ! xcrun simctl list devices booted | grep -q Booted; then
        xcrun simctl boot "${IOS_SIMULATOR:-iPad Pro 11-inch (M5)}"
    fi
    xcrun simctl install booted "$app"
    xcrun simctl launch booted $bundle_id
    # The simulator's window: Device Hub from Xcode 27 (Open Developer
    # Tool > Device Hub), Simulator before.
    xcode_apps=$(xcode-select -p)/../Applications
    for viewer in "$xcode_apps/DeviceHub.app" "$xcode_apps/Simulator.app"; do
        if [ -d "$viewer" ]; then
            open "$viewer"
            break
        fi
    done
fi
