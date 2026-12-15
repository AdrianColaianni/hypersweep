#!/usr/bin/env bash
# Builds the game for a web page and prints the folder that holds it.
#
#   packaging/web/build.sh
#
# Copy what is in the folder to any place on a site. The game fills the page
# that index.html makes. The server must send hypersweep.wasm with the type
# application/wasm. Web servers of the last few years do so unasked.
#
# It needs rustup and nothing else.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
out=$root/target/web
triple=wasm32-unknown-unknown

die() { echo "build.sh: $*" >&2; exit 1; }

for t in cargo rustup sha256sum; do
    command -v $t >/dev/null || die "missing $t"
done

# 1. The game.
rustup target list --installed | grep -qx "$triple" || rustup target add "$triple"
cargo build --manifest-path "$root/Cargo.toml" --release --bin hypersweep --target "$triple" >&2

# 2. The script that loads it: miniquad's loader, taken from the version of
# miniquad that Cargo.lock names, and then our half of src/plat.rs.
miniquad=$(cargo metadata --manifest-path "$root/Cargo.toml" --format-version 1 --locked \
    --filter-platform "$triple" \
    | grep -o '"manifest_path":"[^"]*/miniquad-[^"/]*/Cargo.toml"' | head -n 1 | cut -d'"' -f4)
miniquad=$(dirname "$miniquad")
[ -f "$miniquad/js/gl.js" ] || die "miniquad's gl.js not found"
grep -q '^function miniquad_add_plugin' "$miniquad/js/gl.js" \
    || die "miniquad's gl.js has no miniquad_add_plugin. Did miniquad change?"

rm -rf "$out"
mkdir -p "$out"
install -m 644 "$root/target/$triple/release/hypersweep.wasm" "$out/"
cat "$miniquad/js/gl.js" "$here/plugin.js" > "$out/hypersweep.js"
cp "$here/../android/res/mipmap-xxxhdpi/ic_launcher.png" "$out/icon.png"

# 3. The page. A browser keeps the two files for as long as the page asks for
# them by the same name, so the name carries a number that changes when they do.
build=$(cat "$out/hypersweep.wasm" "$out/hypersweep.js" | sha256sum | cut -c 1-12)
sed "s/BUILD/$build/g" "$here/index.html" > "$out/index.html"

echo "$out"
