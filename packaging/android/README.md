# Hypersweep for Android

`build.sh` makes one APK that runs on Android 6 and later (arm64-v8a,
armeabi-v7a and x86_64). It uses no Gradle: cargo builds the game as a shared
library, and aapt2, javac, d8, zipalign and apksigner pack it around miniquad's
`MainActivity`.

## Packages (Arch Linux)

From the AUR, with `paru -S`:

    android-ndk android-sdk-build-tools android-platform

They go into `/opt/android-sdk` and `/opt/android-ndk`, where `build.sh` looks.
It also needs `rustup`, a JDK (`jdk21-openjdk`), `zip` and, to install on a
phone, `android-tools` for `adb`. The script adds the Rust targets it needs.

To test with no phone, add:

    android-emulator android-sdk-cmdline-tools-latest
    android-google-apis-playstore-x86-64-system-image

## Build and install

    packaging/android/build.sh
    adb install -r target/android/hypersweep-1.3.0.apk

The script prints the path of the APK as its last line. Settings, all optional:

| Variable | Use |
| --- | --- |
| `ABIS="arm64-v8a"` | Build for fewer kinds of processor. |
| `DEBUG=1` | Mark the app debuggable, so `adb shell run-as org.hypersweep.game ls files` works. |
| `TARGET_SDK`, `MIN_SDK` | Default 36 and 23. |
| `PLATFORM="android-37.2"` | Compile against this SDK platform. The default is the newest one installed. |
| `KEYSTORE`, `KEYSTORE_PASS` | Sign with your own key. |

With no `KEYSTORE`, the script signs with the debug key in
`~/.android/debug.keystore` and makes that key if it is missing. Keep the file:
a phone takes an update only if the same key signed it.

## Emulator

    avdmanager create avd -n hs34 -d pixel_8 \
        -k "system-images;android-34;google_apis_playstore;x86_64"
    /opt/android-sdk/emulator/emulator -avd hs34 -no-window -no-audio \
        -no-boot-anim -no-snapshot -gpu swiftshader_indirect &
    adb wait-for-device
    ABIS=x86_64 DEBUG=1 packaging/android/build.sh
    adb install -r target/android/hypersweep-1.3.0.apk
    adb shell am start -n org.hypersweep.game/.MainActivity
    adb exec-out screencap -p > shot.png
    adb emu kill

## Files

| File | What it is |
| --- | --- |
| `build.sh` | The build. |
| `lib.rs` | The root of the shared library: `src/main.rs` plus the `quad_main` that miniquad calls. |
| `AndroidManifest.xml` | App id, name, icon, and the changes the game handles with no restart. |
| `inject/*.java` | Code that `build.sh` puts into miniquad's `MainActivity.java` at the `//% NAME` mark each file is named for. |
| `java/hypersweep_native/Native.java` | The native methods that `src/plat.rs` defines. |
| `res/` | Theme and icon. |
| `make-icon.sh` | Draws the icon into `res/` with ImageMagick. |

The game draws under the status bar, the navigation bar and the camera cutout.
`plat::insets()` tells it how much of each edge they cover.
