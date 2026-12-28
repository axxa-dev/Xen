#!/bin/sh
# sh bench/android/probe/build.sh [x86_64|aarch64] [all|software|gl|vulkan]
set -eu
umask 077
cd "$(dirname "$0")/../../.."
src="$PWD/bench/android/probe"
export TMPDIR="$PWD/target/tmp" CARGO_TARGET_DIR="$PWD/target"
mkdir -p "$TMPDIR"
export JAVA_TOOL_OPTIONS="-Djava.io.tmpdir=$TMPDIR -XX:-UsePerfData"
: "${ANDROID_HOME:?set ANDROID_HOME}" "${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME}"
tools="$ANDROID_HOME/build-tools/${BUILD_TOOLS_VERSION:-35.0.0}"
android="$ANDROID_HOME/platforms/android-35/android.jar"
case "${1:-x86_64}" in
    x86_64|x86_64-linux-android) abi=x86_64 ;;
    aarch64|aarch64-linux-android|arm64-v8a) abi=arm64-v8a ;;
    *) echo "expected x86_64 or aarch64" >&2; exit 2 ;;
esac
case "${2:-all}" in
    all) set -- software gl vulkan ;;
    software|gl|vulkan) set -- "$2" ;;
    *) echo "expected all, software, gl or vulkan" >&2; exit 2 ;;
esac

base="$PWD/target/android-probe"
out="$base/$abi"
work="$out/build"
mkdir -p "$work/classes"
key="$base/debug.p12"
# Disposable local signing identity, reused for adb install -r between variants.
if [ ! -f "$key" ]; then
    keytool -genkeypair -keystore "$key" -storetype PKCS12 -storepass android \
        -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 3650 -dname 'CN=XEN Probe'
fi

javac --release 11 -cp "$android" -d "$work/classes" \
    android/java/dev/xen/ui/XenActivity.java "$src"/java/dev/xen/probe/*.java
"$tools/d8" --lib "$android" --min-api 30 --output "$work" \
    "$work"/classes/dev/xen/ui/*.class "$work"/classes/dev/xen/probe/*.class
"$tools/aapt2" compile "$src/res/xml/method.xml" -o "$work"
"$tools/aapt2" link -I "$android" --manifest "$src/AndroidManifest.xml" \
    "$work/xml_method.xml.flat" -o "$work/base.apk"

for backend do
    (
        cd "$src"
        XEN_BACKEND="$backend" cargo ndk -t "$abi" --platform 30 -o "$work/lib" build --locked
        cd "$work"
        cp base.apk unsigned.apk
        zip -q -0 unsigned.apk classes.dex "lib/$abi/libxen_device_probe.so"
        "$tools/zipalign" -f -P 16 4 unsigned.apk aligned.apk
        "$tools/apksigner" sign --ks "$key" --ks-pass pass:android \
            --out "$out/$backend.apk" aligned.apk
        "$tools/apksigner" verify "$out/$backend.apk"
        "$tools/zipalign" -c -P 16 4 "$out/$backend.apk"
    )
    echo "$out/$backend.apk"
done
