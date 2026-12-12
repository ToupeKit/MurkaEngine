#!/usr/bin/env bash
# Milestone gate (docs/ARCHITECTURE.md §15): formatting, lints, tests and cross builds for both
# Android ABIs. Every milestone must pass it.
#
# Needs: rustup targets aarch64-linux-android and armv7-linux-androideabi, cargo-ndk, cargo-deny, and an
# NDK (ANDROID_NDK_HOME, defaulting to NDK 27.2 under ~/Android/Sdk).
#
#   tools/check.sh                 the gate (fast: no Gradle)
#   tools/check.sh --android-apk   also builds the player debug APK with Gradle
#                                  (android/: ./gradlew :player:assembleDebug; needs the
#                                  Android SDK in ANDROID_HOME or ~/Android/Sdk and JDK 17+)
#   tools/check.sh --strict        also requires a Russian and a Ukrainian text for every
#                                  engine message (murka-i18n feature "strict"; before
#                                  "commit main", docs/m15.1.md §10.2)
set -euo pipefail

android_apk=0
strict=0
for arg in "$@"; do
    case "$arg" in
        --android-apk) android_apk=1 ;;
        --strict) strict=1 ;;
        -h | --help)
            sed -n '2,14p' "$0"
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
if ! cargo deny --version >/dev/null 2>&1; then
    echo "error: cargo-deny not found; install it with: sudo pacman -S cargo-deny" >&2
    exit 1
fi

# Licenses, sources and RustSec advisories of every dependency (deny.toml; docs/audit-1.0.md).
step "cargo deny check"
cargo deny --locked check

step "cargo fmt --check"
cargo fmt --all --check

step "cargo clippy (desktop)"
cargo clippy --locked --workspace --all-targets -- -D warnings

step "cargo test (desktop)"
cargo test --locked --workspace

if [ "$strict" = 1 ]; then
    step "message catalogue complete (murka-i18n --features strict)"
    cargo test --locked -p murka-i18n --features strict
fi

# Exported games carry assets/NOTICES.txt (docs/export.md §15): every third-party crate linked
# into libmurka.so (murka-android, and murka-export which the editor links in) must be listed
# there. Proc-macro crates only run at build time and are not linked.
step "license notices (assets/NOTICES.txt)"
linked=$(
    for target in aarch64-linux-android armv7-linux-androideabi; do
        cargo tree -p murka-android -p murka-export --target "$target" -e normal,no-proc-macro \
            --prefix none
    done | awk 'NF { print $1, substr($2, 2) }' | sort -u | grep -v '^murka-'
)
missing=0
while read -r name version; do
    if ! grep -qF -- "  - $name $version (" assets/NOTICES.txt; then
        echo "error: $name $version is linked into libmurka.so but missing from assets/NOTICES.txt" >&2
        missing=1
    fi
done <<<"$linked"
if [ "$missing" = 1 ]; then
    echo "  add each one with the license text it is used under (docs/export.md §15)" >&2
    exit 1
fi

# murka-cli is the desktop runner (winit/glutin/cpal later); it is never built for Android.
step "cargo build (arm64-v8a, armeabi-v7a)"
cargo ndk --platform "$ANDROID_API" -t arm64-v8a -t armeabi-v7a \
    build --locked --workspace --exclude murka-cli

if [ "$android_apk" = 1 ]; then
    step "gradle :player:assembleDebug"
    : "${ANDROID_HOME:=$HOME/Android/Sdk}"
    export ANDROID_HOME
    (cd ../android && ./gradlew --console=plain :player:assembleDebug)
fi

step "all checks passed"
