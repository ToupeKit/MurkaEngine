#!/usr/bin/env bash
# Regenerates the test fixtures of murka-export (docs/export.md §19) with the SDK's aapt2:
#
#   crates/murka-export/tests/fixtures/AndroidManifest.bin            a player-like manifest
#   crates/murka-export/tests/fixtures/AndroidManifest-provider.bin   + a package-derived authority
#   crates/murka-export/tests/fixtures/AndroidManifest-debuggable.bin built with --debug-mode
#   crates/murka-export/tests/fixtures/template.zip                   a mini player template APK
#   crates/murka-export/tests/fixtures/AndroidManifest.pb             the manifests above in
#   crates/murka-export/tests/fixtures/AndroidManifest-provider.pb    aapt2's protobuf format
#   crates/murka-export/tests/fixtures/AndroidManifest-debuggable.pb  (app bundles, E9)
#   crates/murka-export/tests/fixtures/aab-kit.zip                    a mini AAB kit
#
# The template has the real template's layout (docs/export.md §5.1): AndroidManifest.xml,
# resources.arsc, an adaptive icon with two PNG layers in res/mipmap-xxxhdpi-v4/, a stand-in
# classes.dex and assets/engine/NOTICES.txt. It is named .zip because .gitignore ignores
# *.apk. The AAB kit has the layout of the real one (`./gradlew :player:aabKit`, docs/export.md
# §16): BundleConfig.pb and the base module in protobuf format (base/manifest/,
# base/resources.pb, base/res/, a stand-in base/dex/classes.dex, base/assets/engine/).
# It cannot run on a phone (no real dex); it is for the Rust tests and desktop checks.
# No keys are made here: the tests make theirs at run time.
#
# Needs the Android SDK (ANDROID_HOME or ~/Android/Sdk) with build-tools 36.0.0 and
# platforms;android-36, and python3. Run it once and commit the output (a few KB).
#
#   tools/gen-export-fixtures.sh
set -euo pipefail

case "${1:-}" in
    "") ;;
    -h | --help)
        sed -n '2,18p' "$0"
        exit 0
        ;;
    *)
        echo "error: unknown option $1 (see --help)" >&2
        exit 2
        ;;
esac

cd "$(dirname "$0")/.."
: "${ANDROID_HOME:=$HOME/Android/Sdk}"
AAPT2="$ANDROID_HOME/build-tools/36.0.0/aapt2"
ANDROID_JAR="$ANDROID_HOME/platforms/android-36/android.jar"
for f in "$AAPT2" "$ANDROID_JAR"; do
    if [ ! -e "$f" ]; then
        echo "error: $f not found; install it with sdkmanager \"build-tools;36.0.0\" \"platforms;android-36\"" >&2
        exit 1
    fi
done
OUT=crates/murka-export/tests/fixtures
mkdir -p "$OUT"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

mkdir -p "$WORK/res/mipmap-anydpi-v26" "$WORK/res/mipmap-xxxhdpi" "$WORK/res/values"
cat > "$WORK/res/mipmap-anydpi-v26/ic_launcher.xml" <<'EOF'
<?xml version="1.0" encoding="utf-8"?>
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@mipmap/ic_launcher_background" />
    <foreground android:drawable="@mipmap/ic_launcher_foreground" />
</adaptive-icon>
EOF
cat > "$WORK/res/values/styles.xml" <<'EOF'
<?xml version="1.0" encoding="utf-8"?>
<resources>
    <style name="Theme.Murka.Player" parent="android:Theme.Material.NoActionBar.Fullscreen" />
</resources>
EOF
# Two small placeholder layers (the real template has 432 x 432 ones).
python3 - "$WORK/res/mipmap-xxxhdpi" <<'EOF'
import struct, sys, zlib
def png(path, rgba):
    w = h = 8
    raw = b"".join(b"\0" + bytes(rgba) * w for _ in range(h))
    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
    data += chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")
    open(path, "wb").write(data)
png(sys.argv[1] + "/ic_launcher_background.png", (0x3d, 0x5a, 0xfe, 0xff))
png(sys.argv[1] + "/ic_launcher_foreground.png", (0xff, 0xff, 0xff, 0x80))
EOF

manifest() { # $1 = extra application children
    cat <<EOF
<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    package="com.kbs.murkaengine.player"
    android:versionCode="1"
    android:versionName="0.1.0">
    <uses-sdk android:minSdkVersion="26" android:targetSdkVersion="36" />
    <uses-feature android:glEsVersion="0x00030000" android:required="true" />
    <application
        android:allowBackup="true"
        android:appCategory="game"
        android:enableOnBackInvokedCallback="true"
        android:icon="@mipmap/ic_launcher"
        android:label="MurkaGame"
        android:theme="@style/Theme.Murka.Player">
        <activity
            android:name="com.kbs.murkaengine.player.core.PlayerActivity"
            android:configChanges="density|fontScale|keyboard|keyboardHidden|layoutDirection|locale|mcc|mnc|navigation|orientation|screenLayout|screenSize|smallestScreenSize|touchscreen|uiMode"
            android:exported="true"
            android:launchMode="singleTask"
            android:screenOrientation="sensorPortrait">
            <intent-filter>
                <action android:name="android.intent.action.MAIN" />
                <category android:name="android.intent.category.LAUNCHER" />
            </intent-filter>
        </activity>
$1
    </application>
</manifest>
EOF
}

manifest "" > "$WORK/AndroidManifest.xml"
manifest '        <provider android:name="androidx.core.content.FileProvider"
            android:authorities="com.kbs.murkaengine.player.files" android:exported="false" />' \
    > "$WORK/AndroidManifest-provider.xml"

"$AAPT2" compile --dir "$WORK/res" -o "$WORK/compiled.zip"
link() { # $1 = manifest, $2 = output, $3... = extra flags
    local m=$1 o=$2
    shift 2
    "$AAPT2" link -I "$ANDROID_JAR" --manifest "$m" -o "$o" "$@" "$WORK/compiled.zip"
}
link "$WORK/AndroidManifest.xml" "$WORK/template.apk"
link "$WORK/AndroidManifest-provider.xml" "$WORK/provider.apk"
link "$WORK/AndroidManifest.xml" "$WORK/debuggable.apk" --debug-mode
link "$WORK/AndroidManifest.xml" "$WORK/template-proto.apk" --proto-format
link "$WORK/AndroidManifest-provider.xml" "$WORK/provider-proto.apk" --proto-format
link "$WORK/AndroidManifest.xml" "$WORK/debuggable-proto.apk" --proto-format --debug-mode

python3 - "$WORK" "$OUT" <<'EOF'
import sys, zipfile
work, out = sys.argv[1], sys.argv[2]
def manifest(apk, name):
    with zipfile.ZipFile(f"{work}/{apk}") as z:
        open(f"{out}/{name}", "wb").write(z.read("AndroidManifest.xml"))
manifest("template.apk", "AndroidManifest.bin")
manifest("provider.apk", "AndroidManifest-provider.bin")
manifest("debuggable.apk", "AndroidManifest-debuggable.bin")
manifest("template-proto.apk", "AndroidManifest.pb")
manifest("provider-proto.apk", "AndroidManifest-provider.pb")
manifest("debuggable-proto.apk", "AndroidManifest-debuggable.pb")
# A stand-in dex and the engine assets the real template carries.
with zipfile.ZipFile(f"{work}/template.apk", "a", zipfile.ZIP_DEFLATED) as z:
    for name, data in [
        ("classes.dex", b"dex\n035\0" + b"\0" * 104),
        ("assets/engine/NOTICES.txt", b"MurkaEngine test template\n"),
    ]:
        info = zipfile.ZipInfo(name, date_time=(1981, 1, 1, 0, 0, 0))
        info.compress_type = zipfile.ZIP_DEFLATED
        z.writestr(info, data)
import shutil
shutil.copy(f"{work}/template.apk", f"{out}/template.zip")

# The AAB kit: the proto-format link output moved into the base module, as AGP lays it out.
def field(number, payload):  # a length-delimited protobuf field (payloads < 128 bytes)
    assert len(payload) < 128
    return bytes([number << 3 | 2, len(payload)]) + payload
bundle_config = field(1, field(2, b"1.18.3")) + field(2, field(1, b"") + field(2, bytes([8, 1, 16, 2])))
assets_pb = field(1, field(1, b"assets/engine") + field(2, b""))
with zipfile.ZipFile(f"{work}/template-proto.apk") as src, \
        zipfile.ZipFile(f"{out}/aab-kit.zip", "w", zipfile.ZIP_DEFLATED) as kit:
    def put(name, data):
        info = zipfile.ZipInfo(name, date_time=(1981, 1, 1, 0, 0, 0))
        info.compress_type = zipfile.ZIP_DEFLATED
        kit.writestr(info, data)
    put("BundleConfig.pb", bundle_config)
    for name in sorted(src.namelist()):
        if name == "AndroidManifest.xml":
            put("base/manifest/AndroidManifest.xml", src.read(name))
        elif name == "resources.pb" or name.startswith("res/"):
            put("base/" + name, src.read(name))
    put("base/dex/classes.dex", b"dex\n035\0" + b"\0" * 104)
    put("base/assets/engine/NOTICES.txt", b"MurkaEngine test template\n")
    put("base/assets.pb", assets_pb)
EOF
ls -l "$OUT"
