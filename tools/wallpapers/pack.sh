#!/usr/bin/env bash
# Compress the 8K wallpapers for release and write the manifest the
# installer downloads them by.
#
#   tools/wallpapers/pack.sh [outdir]
#
# PNG is already DEFLATE-compressed, so putting it in a zip saves about
# half a percent. JPEG XL at -q 100 is mathematically lossless — the
# decoded pixels hash identically to the originals, 16-bit depth and
# all — and halves them, which is the difference between a wallpaper
# that fits a release asset and one that does not.
#
# The .jxl files are NOT committed: 597 MB in git history is 597 MB on
# every clone, for ever. They go up as release assets and the installer
# fetches them.
set -euo pipefail
cd "$(dirname "$0")/../.."

SRC=assets/wallpapers
OUT=${1:-dist/wallpapers}
MANIFEST=data/wallpapers.manifest

command -v cjxl >/dev/null || { echo "error: cjxl is missing; install libjxl" >&2; exit 1; }
[[ -d $SRC ]] || { echo "error: no $SRC to pack" >&2; exit 1; }

mkdir -p "$OUT"
: > "$MANIFEST.tmp"

shopt -s nullglob globstar
for png in "$SRC"/**/*.png; do
  rel=${png#"$SRC"/}                 # e.g. homage/sunrise-grove.png
  flat=${rel//\//__}                 # release assets cannot hold a slash
  asset=${flat%.png}.jxl
  if [[ ! -f $OUT/$asset || $png -nt $OUT/$asset ]]; then
    echo "packing $rel"
    cjxl -q 100 -e 7 "$png" "$OUT/$asset" >/dev/null 2>&1
  fi
  sum=$(sha256sum "$OUT/$asset" | cut -d' ' -f1)
  size=$(stat -c %s "$OUT/$asset")
  printf '%s %s %s %s\n' "$asset" "$sum" "$size" "$rel" >> "$MANIFEST.tmp"
done

{
  echo "# BitUI wallpapers, losslessly compressed. One line per picture:"
  echo "#   <release asset> <sha256 of the asset> <bytes> <path under the wallpaper directory>"
  echo "# Regenerate with tools/wallpapers/pack.sh. Do not edit by hand."
  sort "$MANIFEST.tmp"
} > "$MANIFEST"
rm -f "$MANIFEST.tmp"

echo
echo "packed into $OUT ($(du -sh "$OUT" | cut -f1)), manifest at $MANIFEST"
echo "upload with:"
echo "  gh release create v0.1.0 $OUT/*.jxl --title 'BitUI wallpapers' --notes 'Lossless 8K wallpapers'"
