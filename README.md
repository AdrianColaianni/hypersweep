# Hypersweep: 4D Minesweeper

*A break from Factorio and closing timing on your RISC-V core.*

**[Play it in your browser.](https://adriancolaianni.github.io/hypersweep/)** Or put it on [Android or Arch Linux](https://github.com/AdrianColaianni/hypersweep/releases/latest).

![A game of 4D minesweeper in Hypersweep: the pointer rests on a number and its neighbours light up across nine slices of the board](docs/demo.gif)

I've been unhappy with all current 4D minesweeper games so I slopped this up.

## What you get

- **No guessing.** Logic alone solves every board. There is no-one else to blame when you fail.
- **Hints.** Press H. The game rings a safe cell or a mine and outlines the number that proves it. Then it refuses to count the game for a best time and submits an anonymous tip to the FBI informing them of your failure.
- **Undo.** Take back any move, even the mine you just stood on. That one costs you the best time too, but is cheaper than wasting ammunition on your cranium.
- **Too many boards.** 4x4x4x4 is 256 cells and a kind start. 10x10x10x6 is 6,000 cells and 360 mines: the megabase. You can also ask for 50,000 cells, you sick fuck.
- **2D.** 9x9, 16x16 and 30x16, 8 neighbours a cell, as your grandmother played it. Nobody will think less of you. Out loud.

It plays with a mouse, a keyboard or a finger. It saves on close and resumes at the next launch.

## How 4D minesweeper works

A 4D board wants a 4D window, but no compositor can draw one. Until they fix that, the game cuts the board into flat slices and lays them out in a grid: x and y run inside a slice, z runs across the screen and w runs down it.

A number counts the mines among a cell's neighbours. Those are the 3x3 block around the cell in its own slice, and the same block in each of the 8 slices around that slice. That is 3x3x3x3 less the cell itself: 80. The flat game has 8 and people still lose.

![A 6x6x6x6 minesweeper board with one number pinned and its 80 neighbours lit across nine slices](docs/hard.png)

When two numbers argue over the same cells, pin both. The game lights the cells that only the second one touches, and opens them when the two numbers prove them safe.

## Controls

| Mouse or key | Touch | What it does |
| --- | --- | --- |
| Left click | Hold | Open a cell |
| Right click | Tap | Flag a cell |
| Left click a number | Tap a number | Flag the neighbours that must be mines, or open the rest once its mines are flagged |
| Middle click or P | Hold a number | Pin a number |
| Wheel | Pinch | Zoom |
| H | Hint | Show a safe cell, a mine or a wrong flag |
| U or Ctrl+Z | Undo | Take back the last move |

Press F1 in the game for the rest. The keyboard alone can play: the arrows and W A S D move a cursor along all four axes. On a 2D board both sets do the same thing.

## Install

### Browser

[play it here](https://adriancolaianni.github.io/hypersweep/).  Supports desktop & mobile.

### Android

Download the APK from the [latest release](https://github.com/AdrianColaianni/hypersweep/releases/latest) and open it. It runs on Android 6 and later and asks for no permissions. A tap plants a flag and a hold opens a cell, so a stray thumb costs you nothing.

<img src="docs/phone.png" width="270" alt="Hypersweep, a 4D minesweeper game, on an Android phone">

### Arch Linux

Each [release](https://github.com/AdrianColaianni/hypersweep/releases/latest) has a built package:

```sh
sudo pacman -U hypersweep-*.pkg.tar.zst
```

Or build the newest commit:

```sh
cd packaging/arch
makepkg -si
```

### From source

```sh
cargo run --release
```

This needs Rust and nothing else. It works on Linux. No one has tried the rest.

## Christmas

In December the game hangs up lights and snows on your board. You did not ask for this.

![Hypersweep in its Christmas theme, with snow and a string of lights](docs/xmas.png)

## Build

### The Android app

```sh
packaging/android/build.sh
adb install -r target/android/hypersweep-1.3.0.apk
```

`packaging/android/README.md` lists the packages the build needs.

### The web page

```sh
packaging/web/build.sh
```

This fills `target/web` with five files. Copy them to a folder of their own on a site, and the game fills the page that `index.html` makes. Set `SITE_URL` to the address the page will have, and the page gives that address to search engines and link previews:

```sh
SITE_URL=https://example.org/hypersweep/ packaging/web/build.sh
```

### A release

Set the version in `Cargo.toml` and in the APK names in both READMEs, then push a tag:

```sh
git tag -a v1.3.0 -m "Hypersweep 1.3.0"
git push origin master v1.3.0
```

`.github/workflows/release.yml` then builds the APK and the Arch package and puts them on a GitHub release. `.github/workflows/pages.yml` builds the web page and puts it on GitHub Pages.

## Licence

Copyright (C) 2026 Adrian Colaianni.

Hypersweep is free software under the [GNU General Public License, version 3](LICENSE). You may use it, change it and share it. If you share a changed copy, it must carry the same licence and come with its source.

`assets/font.ttf` is Liberation Sans Bold, under the SIL Open Font License 1.1.
