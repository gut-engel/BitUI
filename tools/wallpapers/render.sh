#!/usr/bin/env bash
# Render BitUI's wallpapers.
#
#   ./render.sh preview            every scene at 1920x1080, quick
#   ./render.sh full               every scene at 7680x4320
#   ./render.sh preview ridgelines moor    only scenes matching those names
#
# Output goes to assets/wallpapers unless WALL_OUT says otherwise.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
mode="${1:-preview}"
shift || true

case "$mode" in
  preview) export WALL_W=1920  WALL_H=1080 WALL_SAMPLES="${WALL_SAMPLES:-110}" ;;
  full)    export WALL_W=7680  WALL_H=4320 WALL_SAMPLES="${WALL_SAMPLES:-}"    ;;
  *) echo "usage: $0 [preview|full] [scene-name-filter ...]" >&2; exit 2 ;;
esac
# An empty WALL_SAMPLES means "use whatever each scene asked for", which
# is what the full renders want — the scenes know how noisy they are.
[ -z "${WALL_SAMPLES:-}" ] && unset WALL_SAMPLES

scenes=()
for path in "$here"/scenes/*.py; do
  name="$(basename "$path" .py)"
  if [ "$#" -eq 0 ]; then
    scenes+=("$path")
  else
    for want in "$@"; do
      case "$name" in *"$want"*) scenes+=("$path"); break ;; esac
    done
  fi
done

printf 'rendering %d scene(s) at %sx%s\n' "${#scenes[@]}" "$WALL_W" "$WALL_H"
for path in "${scenes[@]}"; do
  name="$(basename "$path" .py)"
  start=$SECONDS
  if ! blender -b --python "$path" >/tmp/wall-$name.log 2>&1; then
    echo "FAILED  $name  (see /tmp/wall-$name.log)" >&2
    exit 1
  fi
  printf '  %-24s %4ds\n' "$name" "$((SECONDS - start))"
done
