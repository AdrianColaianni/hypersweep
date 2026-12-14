# Hypersweep

Minesweeper on a 4D grid. Written in Rust, with a native window.

## Run

```
cargo run --release
```

Press F1 in the game for the controls.

## What it does

- Shows the 4D board as a grid of flat slices. Point at a cell and every cell it touches lights up.
- Builds boards that logic alone can clear. The first click is always safe.
- Gives hints with their proof, undo (even after a mine), zoom, pan and full keyboard play.
- Has 8 preset boards, from 4x4x4x4 to 10x10x10x6, plus custom sizes.
- Saves your game and best times in `~/.config/hypersweep/`.

## Font

`assets/font.ttf` is Liberation Sans Bold, under the SIL Open Font License 1.1.
