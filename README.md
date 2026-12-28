# Hypersweep: 4D Minesweeper

Minesweeper on 2D and 4D boards.

**[Play it in your browser.](https://adriancolaianni.github.io/hypersweep/)** Or put it on [Android or Arch Linux](https://github.com/AdrianColaianni/hypersweep/releases/latest).

![A game of 4D minesweeper in Hypersweep: the pointer rests on a number and its neighbours light up across nine slices of the board](docs/demo.gif)

## What you get

- **No guessing.** Logic alone solves every board.
- **Hints.** Press H. The game rings a safe cell or a mine and outlines the number that proves it. A game with a hint sets no best time.
- **Undo.** Take back any move, even a hit mine. A game with an undone mine sets no best time.
- **Many board sizes.** The 4D boards run from 4x4x4x4 with 6 mines to 10x10x10x6 with 360. Custom boards go up to 50,000 cells.
- **2D.** The 2D boards are 9x9, 16x16 and 30x16.
- **Progressive mode.** It starts on the easiest board, 4D or 2D. Each win adds a mine and each mine you hit takes one away. The board grows and shrinks to fit the mines.

It plays with a mouse, a keyboard or a finger. It saves on close and resumes at the next launch.

## How 4D minesweeper works

The game cuts the board into flat slices and lays them out in a grid: x and y run inside a slice, z runs across the screen and w runs down it.

A number counts the mines among a cell's neighbours. Those are the 3x3 block around the cell in its own slice, and the same block in each of the 8 slices around that slice. That is 3x3x3x3 less the cell itself: 80. On a 2D board it is 8.

![A 6x6x6x6 minesweeper board with one number pinned and its 80 neighbours lit across nine slices](docs/hard.png)

To compare two numbers that share cells, pin both. The game lights the cells that only the second one touches, and opens them when the two numbers prove them safe.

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

[Play it here](https://adriancolaianni.github.io/hypersweep/), on a desktop or a phone.

### Android

Download the APK from the [latest release](https://github.com/AdrianColaianni/hypersweep/releases/latest) and open it. It runs on Android 6 and later and asks for no permissions. A tap plants a flag and a hold opens a cell, so a stray tap opens nothing.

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

This needs only Rust. It works on Linux and is untested on other systems.

## Christmas

In December the game adds lights and snow. You can switch the theme on or off in the menu at any time of year. To save power, the snow falls at 30 frames a second on battery, and rests after two minutes with no input.

![Hypersweep in its Christmas theme, with snow and a string of lights](docs/xmas.png)

## Build

### The Android app

```sh
packaging/android/build.sh
adb install -r target/android/hypersweep-1.5.0.apk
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

Set the version in `Cargo.toml` and in the APK names in both READMEs, then push master, and the tag after it on its own:

```sh
git push origin master
git tag -a v1.5.0 -m "Hypersweep 1.5.0"
git push origin v1.5.0
```

`.github/workflows/release.yml` then builds the APK and the Arch package and puts them on a GitHub release. `.github/workflows/pages.yml` builds the web page and puts it on GitHub Pages.

## Licence

Copyright (C) 2026 Adrian Colaianni.

Hypersweep is free software under the [GNU General Public License, version 3](LICENSE). You may use it, change it and share it. If you share a changed copy, it must carry the same licence and come with its source.

`assets/font.ttf` is Liberation Sans Bold, under the SIL Open Font License 1.1.
