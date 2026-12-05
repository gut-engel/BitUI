#!/usr/bin/env bash
# Stop every BitUI process started from this checkout.
#
# Matches on /proc/<pid>/exe rather than process names, because:
#   * "bitui-compositor" is 16 characters and `pgrep -x` cannot match a comm
#     name longer than 15;
#   * `pgrep -f bitui-compositor` also matches the shell running the pattern,
#     so it kills its own caller;
#   * after a rebuild the exe link reads "<path> (deleted)", which a naive
#     exact-path match misses — which is how stale compositors survive.
set -uo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
signal=${1:-TERM}
found=0

for proc in /proc/[0-9]*; do
  exe=$(readlink "$proc/exe" 2>/dev/null) || continue
  # Strip the " (deleted)" suffix left behind by a rebuild.
  clean=${exe% (deleted)}
  case "$clean" in
    "$ROOT"/target/*/bitui-*|"$ROOT"/*/target/*/bitui-*)
      pid=${proc#/proc/}
      echo "stopping $pid  ${clean##*/}"
      kill "-$signal" "$pid" 2>/dev/null
      found=1
      ;;
  esac
done

if (( found == 0 )); then
  echo "nothing running"
  exit 0
fi

sleep 1
# Anything still alive after SIGTERM gets SIGKILL.
for proc in /proc/[0-9]*; do
  exe=$(readlink "$proc/exe" 2>/dev/null) || continue
  clean=${exe% (deleted)}
  case "$clean" in
    "$ROOT"/target/*/bitui-*|"$ROOT"/*/target/*/bitui-*)
      pid=${proc#/proc/}
      echo "SIGKILL $pid"
      kill -9 "$pid" 2>/dev/null
      ;;
  esac
done
echo "done"
