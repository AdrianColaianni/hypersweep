#!/usr/bin/env bash
# Draws the app icon into res/ with ImageMagick: a flag and three numbers on a
# two by two grid of cells, in the Rose Pine colours of the game.
# Run it again only to change the icon. The PNG files it writes are kept in git.
set -euo pipefail
cd "$(dirname "$0")"

base='#191724' surface='#1f1d2e' overlay='#26233a' edge='#403d52'
love='#eb6f92' gold='#f6c177' foam='#9ccfd8' iris='#c4a7e7' text='#e0def4'
font=../../assets/font.ttf
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# The master picture is 1728 px square: 108 dp at 16 px per dp. Android may
# crop an adaptive icon to the middle 66 dp, so the grid stays inside that.
cell=440 gap=56 round=72
a=$(( (1728 - 2 * cell - gap) / 2 ))   # left and top of the first cell
b=$(( a + cell + gap ))                # left and top of the second cell

cell() { # x y fill
    echo "fill $3 stroke $edge stroke-width 10 roundrectangle $1,$2 $(( $1 + cell )),$(( $2 + cell )) $round,$round"
}

# Flag in the top left cell: a pole with a foot and a red pennant.
px=$(( a + 145 )) top=$(( a + 80 )) foot=$(( a + cell - 80 ))
flag="fill $text stroke none roundrectangle $px,$top $(( px + 30 )),$foot 15,15
      roundrectangle $(( px - 70 )),$(( foot - 30 )) $(( px + 100 )),$foot 15,15
      fill $love polygon $(( px + 30 )),$top $(( px + 220 )),$(( top + 95 )) $(( px + 30 )),$(( top + 190 ))"

magick -size 1728x1728 xc:none \
    -draw "$(cell $a $a $overlay)" \
    -draw "$(cell $b $a $surface)" \
    -draw "$(cell $a $b $surface)" \
    -draw "$(cell $b $b $surface)" \
    -draw "$flag" \
    -font "$font" -pointsize 330 -gravity Center \
    -fill "$foam" -annotate +$(( b + cell / 2 - 864 ))+$(( a + cell / 2 - 864 )) 1 \
    -fill "$gold" -annotate +$(( a + cell / 2 - 864 ))+$(( b + cell / 2 - 864 )) 2 \
    -fill "$iris" -annotate +$(( b + cell / 2 - 864 ))+$(( b + cell / 2 - 864 )) 3 \
    "$tmp/fore.png"

# Old launchers (before Android 8) show a plain picture: the same grid, larger,
# on a rounded square or a disc.
magick "$tmp/fore.png" -gravity Center -crop 1040x1040+0+0 +repage -resize 1400x1400 "$tmp/big.png"
magick -size 1728x1728 xc:none -fill "$base" -draw "roundrectangle 72,72 1656,1656 300,300" \
    "$tmp/big.png" -gravity Center -composite "$tmp/square.png"
magick "$tmp/fore.png" -gravity Center -crop 1040x1040+0+0 +repage -resize 1080x1080 "$tmp/small.png"
magick -size 1728x1728 xc:none -fill "$base" -draw "circle 864,864 864,40" \
    "$tmp/small.png" -gravity Center -composite "$tmp/round.png"

# name:px per dp times 4
for d in mdpi:4 hdpi:6 xhdpi:8 xxhdpi:12 xxxhdpi:16; do
    dir=res/mipmap-${d%%:*} q=${d##*:}
    mkdir -p "$dir"
    magick "$tmp/fore.png" -resize $(( 27 * q ))x -strip -depth 8 "$dir/ic_launcher_foreground.png"
    magick "$tmp/square.png" -resize $(( 12 * q ))x -strip -depth 8 "$dir/ic_launcher.png"
    magick "$tmp/round.png" -resize $(( 12 * q ))x -strip -depth 8 "$dir/ic_launcher_round.png"
done

# Android 8 and later: the launcher cuts its own shape out of two layers.
mkdir -p res/mipmap-anydpi-v26
for name in ic_launcher ic_launcher_round; do
    cat > res/mipmap-anydpi-v26/$name.xml <<XML
<?xml version="1.0" encoding="utf-8"?>
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@color/base" />
    <foreground android:drawable="@mipmap/ic_launcher_foreground" />
</adaptive-icon>
XML
done
echo "Wrote the icon into $(pwd)/res"
