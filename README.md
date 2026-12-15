# Hypersweep

I was unhappy w/ all current 4D minesweeper games so I slopped this up.

## Run

```
cargo run --release
```

Press F1 in the game for the controls.

In December the game wears a Christmas theme with falling snow. Menu has the switch.

## Install on Arch

```
cd packaging/arch
makepkg -si
```

Each [release](https://github.com/AdrianColaianni/hypersweep/releases/latest) has a built package too: `sudo pacman -U hypersweep-*.pkg.tar.zst`.

## Install on Android

```sh
packaging/android/build.sh
adb install -r target/android/hypersweep-1.3.0.apk
```

A tap plants a flag and a hold opens a cell. `packaging/android/README.md` lists the packages the build needs. Each release has a built APK too.

## Put on a website

```sh
packaging/web/build.sh
```

This fills `target/web` with four files. Copy them to a folder of their own on the site. The game fills the page that `index.html` makes, and the browser keeps the settings, best times and the game in progress. A phone gets the touch controls.

## Release

Set the version in `Cargo.toml` and in the APK names in both READMEs, then push a tag:

```sh
git tag -a v1.3.0 -m "Hypersweep 1.3.0"
git push origin master v1.3.0
```

`.github/workflows/release.yml` then builds the APK and the Arch package and puts them on a GitHub release.

## Font

`assets/font.ttf` is Liberation Sans Bold, under the SIL Open Font License 1.1.
