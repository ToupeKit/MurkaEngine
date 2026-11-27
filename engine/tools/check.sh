#!/usr/bin/env bash
# Milestone gate (docs/ARCHITECTURE.md §15): formatting, lints, tests and cross builds for both
# Android ABIs. Every milestone must pass it.
#
# Needs: rustup targets aarch64-linux-android and armv7-linux-androideabi, cargo-ndk, and an
# NDK (ANDROID_NDK_HOME, defaulting to NDK 27.2 under ~/Android/Sdk).
#
#   tools/check.sh                 the gate (fast: no Gradle)
#   tools/check.sh --android-apk   also builds the player debug APK with Gradle
#                                  (android/: ./gradlew :player:assembleDebug; needs the
#                                  Android SDK in ANDROID_HOME or ~/Android/Sdk and JDK 17+)
set -euo pipefail

android_apk=0
for arg in "$@"; do
    case "$arg" in
        --android-apk) android_apk=1 ;;
        -h | --help)
            sed -n '2,11p' "$0"
            exit 0
            ;;
        *)
            echo "error: unknown option $arg (see --help)" >&2
            exit 2
            ;;
    esac
done

cd "$(dirname "$0")/.."

: "${ANDROID_NDK_HOME:=$HOME/Android/Sdk/ndk/27.2.12479018}"
export ANDROID_NDK_HOME
# minSdk of the Android apps (AAudio needs API 26).
ANDROID_API=26

step() { printf '\n==> %s\n' "$*"; }

if ! cargo ndk --version >/dev/null 2>&1; then
    echo "error: cargo-ndk not found; install it with: cargo install cargo-ndk" >&2
    exit 1
fi
if [ ! -d "$ANDROID_NDK_HOME" ]; then
    echo "error: NDK not found at $ANDROID_NDK_HOME (set ANDROID_NDK_HOME)" >&2
    exit 1
fi

step "cargo fmt --check"
cargo fmt --all --check

step "cargo clippy (desktop)"
cargo clippy --workspace --all-targets -- -D warnings

step "cargo test (desktop)"
cargo test --workspace

# murka-cli is the desktop runner (winit/glutin/cpal later); it is never built for Android.
step "cargo build (arm64-v8a, armeabi-v7a)"
cargo ndk --platform "$ANDROID_API" -t arm64-v8a -t armeabi-v7a \
    build --workspace --exclude murka-cli

if [ "$android_apk" = 1 ]; then
    step "gradle :player:assembleDebug"
    : "${ANDROID_HOME:=$HOME/Android/Sdk}"
    export ANDROID_HOME
    (cd ../android && ./gradlew --console=plain :player:assembleDebug)
fi

step "all checks passed"
