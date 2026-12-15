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

## Install on Android

```sh
packaging/android/build.sh
adb install -r target/android/hypersweep-1.3.0.apk
```

A tap plants a flag and a hold opens a cell. `packaging/android/README.md` lists the packages the build needs.

## Put on a website

```sh
packaging/web/build.sh
```

This fills `target/web` with four files. Copy them to a folder of their own on the site. The game fills the page that `index.html` makes, and the browser keeps the settings, best times and the game in progress. A phone gets the touch controls.

## Font

`assets/font.ttf` is Liberation Sans Bold, under the SIL Open Font License 1.1.
