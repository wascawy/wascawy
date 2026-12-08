#!/bin/sh
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

# Builds the iPadOS app for the iPad simulator (default) or an iPad, and
# with --run installs and starts it.
#
#   sh apps/wascawy/ios-build.sh [--device] [--run]
#
# Simulator: --run uses the booted simulator, or boots IOS_SIMULATOR (a
# name or UDID; default "iPad Pro 11-inch (M5)").
# Device: needs WASCAWY_IOS_TEAM, the team ID of an Apple account signed
# into Xcode (Settings > Apple Accounts; a free personal team will do for
# your own iPad), and the iPad paired with Developer Mode on. --run
# installs on IOS_DEVICE (a UDID; default the iPad connected).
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
for arg in "$@"; do
    case $arg in
    --device) device=1 ;;
    --run) run=1 ;;
    *)
        echo "usage: $0 [--device] [--run]" >&2
        exit 2
        ;;
    esac
done

fail() {
    echo "$*" >&2
    exit 1
}

if [ $device = 1 ]; then
    qt=${QT_IOS:-$qt_root/ios}
    sdk=iphoneos
    rust_target=aarch64-apple-ios
    build=${BUILD_DIR:-$repo/target/ios-device}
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

"$qt/bin/qt-cmake" -S "$repo/apps/wascawy" -B "$build" -G Xcode \
    -DQT_HOST_PATH="$qt_host" \
    -DCMAKE_OSX_SYSROOT=$sdk \
    -DCMAKE_OSX_ARCHITECTURES=arm64 \
    -DRust_CARGO_TARGET=$rust_target \
    -DRust_COMPILER="$(rustup which rustc)" \
    -DRust_CARGO="$(rustup which cargo)" \
    -DWASCAWY_IOS_TEAM="${WASCAWY_IOS_TEAM:-}"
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
