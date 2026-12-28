#!/usr/bin/env bash
# Builds the Android app and prints the path of the APK.
#
#   packaging/android/build.sh            arm64-v8a, armeabi-v7a and x86_64
#   ABIS="arm64-v8a" packaging/android/build.sh
#   DEBUG=1 packaging/android/build.sh    lets "adb shell run-as" read the game's files
#
# It needs the Android SDK build tools, one SDK platform, the NDK, a JDK and
# rustup. README.md lists the packages. No Gradle: aapt2, javac, d8, zipalign
# and apksigner do the packing.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
out=$root/target/android

app_id=org.hypersweep.game
lib=hypersweep
min_sdk=${MIN_SDK:-23}
target_sdk=${TARGET_SDK:-36}
abis=${ABIS:-arm64-v8a armeabi-v7a x86_64}

die() { echo "build.sh: $*" >&2; exit 1; }

# Find the tools.
sdk=
for d in "${ANDROID_HOME:-}" "${ANDROID_SDK_ROOT:-}" /opt/android-sdk "$HOME/Android/Sdk"; do
    if [ -n "$d" ] && [ -d "$d/build-tools" ]; then sdk=$d; break; fi
done
[ -n "$sdk" ] || die "no Android SDK found. Set ANDROID_HOME."
ndk=
for d in "${ANDROID_NDK_HOME:-}" "${ANDROID_NDK_ROOT:-}" /opt/android-ndk $(ls -d "$sdk"/ndk/* 2>/dev/null | sort -V | tac); do
    if [ -n "$d" ] && [ -d "$d/toolchains/llvm/prebuilt/linux-x86_64/bin" ]; then ndk=$d; break; fi
done
[ -n "$ndk" ] || die "no Android NDK found. Set ANDROID_NDK_HOME."
tools=$(ls -d "$sdk"/build-tools/* | sort -V | tail -n 1)
platform_jar=$(ls "$sdk"/platforms/${PLATFORM:-*}/android.jar 2>/dev/null | sort -V | tail -n 1)
[ -n "$platform_jar" ] || die "no SDK platform ${PLATFORM:-} found in $sdk/platforms."
bin=$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin
for t in "$tools/aapt2" "$tools/d8" "$tools/zipalign" "$tools/apksigner"; do
    [ -x "$t" ] || die "missing $t"
done
for t in cargo rustup javac keytool zip; do
    command -v $t >/dev/null || die "missing $t"
done

version=$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$root/Cargo.toml" | head -n 1)
IFS=. read -r major minor patch <<<"$version"
version_code=$(( major * 10000 + minor * 100 + patch ))

# 1. The game, as one shared library for each kind of processor.
rm -rf "$out/apk" "$out/classes" "$out/java"
mkdir -p "$out/apk" "$out/classes" "$out/java"
for abi in $abis; do
    case $abi in
        arm64-v8a) triple=aarch64-linux-android clang=aarch64-linux-android ;;
        armeabi-v7a) triple=armv7-linux-androideabi clang=armv7a-linux-androideabi ;;
        x86_64) triple=x86_64-linux-android clang=x86_64-linux-android ;;
        x86) triple=i686-linux-android clang=i686-linux-android ;;
        *) die "unknown ABI $abi" ;;
    esac
    rustup target list --installed | grep -qx "$triple" || rustup target add "$triple"
    env_name=$(echo "$triple" | tr 'a-z-' 'A-Z_')
    echo "Building $lib for $abi" >&2
    # 16 KB pages: some Android 15 phones load nothing else.
    env "CARGO_TARGET_${env_name}_LINKER=$bin/$clang$min_sdk-clang" \
        "CARGO_TARGET_${env_name}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384" \
        cargo build --manifest-path "$root/Cargo.toml" --release --lib --target "$triple" >&2
    mkdir -p "$out/apk/lib/$abi"
    cp "$root/target/$triple/release/lib$lib.so" "$out/apk/lib/$abi/"
done

# 2. The Java side: miniquad's activity, taken from the version of miniquad
# that Cargo.lock names, with our code put in at its "//% NAME" marks.
miniquad=$(cargo metadata --manifest-path "$root/Cargo.toml" --format-version 1 --locked \
    --filter-platform aarch64-linux-android \
    | grep -o '"manifest_path":"[^"]*/miniquad-[^"/]*/Cargo.toml"' | head -n 1 | cut -d'"' -f4)
miniquad=$(dirname "$miniquad")
[ -f "$miniquad/java/MainActivity.java" ] || die "miniquad's MainActivity.java not found"
pkg_dir=$out/java/$(echo "$app_id" | tr . /)
mkdir -p "$pkg_dir" "$out/java/quad_native"
cp "$miniquad/java/QuadNative.java" "$out/java/quad_native/"
cp -r "$here/java/." "$out/java/"
script=("-e" "s/TARGET_PACKAGE_NAME/$app_id/" "-e" "s/LIBRARY_NAME/$lib/")
for f in "$here"/inject/*.java; do
    mark=$(basename "$f" .java)
    grep -q "^ *//% $mark\$" "$miniquad/java/MainActivity.java" \
        || die "miniquad's MainActivity.java has no '//% $mark' mark. Did miniquad change?"
    script+=("-e" "/^ *\/\/% $mark\$/r $f")
done
# The game outlives an activity: see quad_main in lib.rs. So drop the call that
# tells miniquad to stop its loop when an activity is destroyed.
stop='QuadNative.activityOnDestroy();'
grep -q "^ *$stop\$" "$miniquad/java/MainActivity.java" \
    || die "miniquad's MainActivity.java has no '$stop'. Did miniquad change?"
script+=("-e" "/^ *$stop\$/d")
# miniquad's key listener says it used every key, so Android never acts on the
# volume, media and other system keys. Hand those back, all but Back, which
# the game uses.
on_key='public boolean onKey(View v, int keyCode, KeyEvent event) {'
grep -q "^ *$on_key\$" "$miniquad/java/MainActivity.java" \
    || die "miniquad's MainActivity.java has no '$on_key'. Did miniquad change?"
script+=("-e" "/^ *$on_key\$/a if (event.isSystem() && keyCode != KeyEvent.KEYCODE_BACK) return false;")
sed "${script[@]}" "$miniquad/java/MainActivity.java" > "$pkg_dir/MainActivity.java"
javac -nowarn -Xlint:-options -source 11 -target 11 -encoding UTF-8 \
    -classpath "$platform_jar" -d "$out/classes" $(find "$out/java" -name '*.java')
"$tools/d8" --release --min-api "$min_sdk" --lib "$platform_jar" --output "$out/apk" \
    $(find "$out/classes" -name '*.class')

# 3. Resources and manifest.
"$tools/aapt2" compile --dir "$here/res" -o "$out/res.zip"
"$tools/aapt2" link -o "$out/unsigned.apk" -I "$platform_jar" \
    --manifest "$here/AndroidManifest.xml" \
    --min-sdk-version "$min_sdk" --target-sdk-version "$target_sdk" \
    --version-code "$version_code" --version-name "$version" \
    ${DEBUG:+--debug-mode} \
    "$out/res.zip"

# 4. Pack, align and sign. The debug key is the one Android Studio would use.
# Keep it: Android takes an update only if the same key signed it.
(cd "$out/apk" && zip -q -r "$out/unsigned.apk" classes.dex lib)
"$tools/zipalign" -f -P 16 4 "$out/unsigned.apk" "$out/aligned.apk"
key=${KEYSTORE:-$HOME/.android/debug.keystore}
if [ ! -f "$key" ]; then
    mkdir -p "$(dirname "$key")"
    keytool -genkeypair -keystore "$key" -storepass android -keypass android \
        -alias androiddebugkey -dname "CN=Android Debug,O=Android,C=US" \
        -keyalg RSA -keysize 2048 -validity 10950 >&2
fi
apk=$out/hypersweep-$version.apk
"$tools/apksigner" sign --ks "$key" --ks-pass "pass:${KEYSTORE_PASS:-android}" \
    --min-sdk-version "$min_sdk" --out "$apk" "$out/aligned.apk"
rm -f "$out/unsigned.apk" "$out/aligned.apk" "$apk.idsig"
echo "$apk"
