#!/bin/sh
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

# Builds the Android APK (arm64), signed with a development key, and
# optionally installs and starts it on the device adb sees (an emulator or
# a phone; set ANDROID_SERIAL to choose one).
#
#   sh apps/wascawy/android-build.sh [--install] [--run]
#
# Needs Qt for Android at the same version as the host Qt, the Android SDK
# with NDK $NDK_VERSION, rustup with the aarch64-linux-android target, and
# a JDK. The defaults below fit a Mac with Homebrew Qt and Android Studio;
# override them with environment variables. See README.md, "Android".

set -eu

NDK_VERSION=30.0.16248370 # the NDK Qt 6.12 was built with

repo=$(cd "$(dirname "$0")/../.." && pwd)
build=${BUILD_DIR:-$repo/target/android-build}
qt_android=${QT_ANDROID:-$HOME/Qt/6.12.1/android_arm64_v8a}
qt_host=${QT_HOST_PATH:-/opt/homebrew/opt/qt}
case $(uname) in
Darwin) default_sdk=$HOME/Library/Android/sdk ;;
*) default_sdk=$HOME/Android/Sdk ;;
esac
sdk=${ANDROID_SDK_ROOT:-$default_sdk}
ndk=${ANDROID_NDK_ROOT:-$sdk/ndk/$NDK_VERSION}
if [ -z "${JAVA_HOME:-}" ] && [ -d "/Applications/Android Studio.app/Contents/jbr/Contents/Home" ]; then
    JAVA_HOME="/Applications/Android Studio.app/Contents/jbr/Contents/Home"
fi
export JAVA_HOME
# A throwaway key for development builds (samples/ is ignored by git).
keystore=${WASCAWY_KEYSTORE:-$repo/samples/android-dev.keystore}

install=0
run=0
for arg in "$@"; do
    case $arg in
    --install) install=1 ;;
    --run) install=1 run=1 ;;
    *) echo "usage: $0 [--install] [--run]" >&2; exit 2 ;;
    esac
done

fail() { echo "android-build: $*" >&2; exit 1; }

[ -d "$qt_android" ] || fail "no Qt for Android at $qt_android (set QT_ANDROID)"
[ -d "$ndk" ] || fail "no NDK at $ndk (install NDK $NDK_VERSION, or set ANDROID_NDK_ROOT)"
[ -n "${JAVA_HOME:-}" ] || fail "set JAVA_HOME to a JDK (17 or later)"
qt_version() { sed -n 's/^set(PACKAGE_VERSION "\(.*\)")$/\1/p' "$1"/lib/cmake/Qt6/Qt6ConfigVersion*.cmake | head -1; }
[ "$(qt_version "$qt_android")" = "$(qt_version "$qt_host")" ] \
    || fail "Qt for Android is $(qt_version "$qt_android") but the host Qt is $(qt_version "$qt_host"); they must match"

# Corrosion wants the toolchain's own rustc, not rustup's proxy.
command -v rustup >/dev/null || PATH=/opt/homebrew/opt/rustup/bin:$PATH
command -v rustup >/dev/null || fail "rustup not found (Android needs its targets)"
rustup target list --installed | grep -qx aarch64-linux-android \
    || fail "run: rustup target add aarch64-linux-android"

if [ ! -f "$keystore" ]; then
    mkdir -p "$(dirname "$keystore")"
    "$JAVA_HOME/bin/keytool" -genkeypair -keystore "$keystore" -storepass android -keypass android \
        -alias dev -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Wascawy development"
fi

"$qt_android/bin/qt-cmake" -S "$repo/apps/wascawy" -B "$build" -G Ninja \
    -DCMAKE_BUILD_TYPE=Release \
    -DQT_HOST_PATH="$qt_host" \
    -DANDROID_SDK_ROOT="$sdk" -DANDROID_NDK_ROOT="$ndk" \
    -DRust_COMPILER="$(rustup which rustc)" -DRust_CARGO="$(rustup which cargo)" \
    -DQT_ANDROID_SIGN_APK=ON

# androiddeployqt adds to the package's libraries but never removes any,
# and the apk target only reruns when the app library changes: start the
# package afresh each time so it holds exactly what's deployed now.
rm -rf "$build/android-build/libs" "$build/android-build/wascawy.apk"

QT_ANDROID_KEYSTORE_PATH=$keystore QT_ANDROID_KEYSTORE_ALIAS=dev \
QT_ANDROID_KEYSTORE_STORE_PASS=android QT_ANDROID_KEYSTORE_KEY_PASS=android \
    cmake --build "$build" --target apk

apk=$build/android-build/build/outputs/apk/release/android-build-release-signed.apk
[ -f "$apk" ] || fail "no signed APK at $apk"
echo "APK: $apk"

if [ $install = 1 ]; then
    "$sdk/platform-tools/adb" install -r "$apk"
fi
if [ $run = 1 ]; then
    "$sdk/platform-tools/adb" shell am start -n io.github.wascawy.Wascawy/org.qtproject.qt.android.bindings.QtActivity
fi
