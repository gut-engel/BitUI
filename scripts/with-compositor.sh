#!/usr/bin/env bash
# Run a command against a freshly started BitUI compositor, then always shut
# it down again.
#
#   scripts/with-compositor.sh bitui-probe globals
#   scripts/with-compositor.sh -- sh -c 'echo $WAYLAND_DISPLAY'
#
# The compositor runs in its own process group and the group is killed on
# exit, including on error or Ctrl-C, so a nested compositor window is never
# left behind on the developer's desktop. Use this instead of backgrounding a
# compositor by hand.
#
# The command is run with WAYLAND_DISPLAY pointing at the new compositor.
# Exit status is the command's own.
set -uo pipefail
cd "$(dirname "$0")/.."

[[ "${1:-}" == "--" ]] && shift
if [[ $# -eq 0 ]]; then
  echo "usage: $0 [--] <command> [args...]" >&2
  exit 2
fi

COMPOSITOR=./target/release/bitui-compositor
# Always build. This used to build only when the binary was missing, which
# meant every run after the first silently tested whatever was last
# compiled — a test can pass against code that no longer exists. Cargo
# does nothing when it is already up to date, so this costs nothing.
cargo build --release -p bitui-compositor -p bitui-terminal -p bitui-settings --quiet || exit 1

if [[ -z "${WAYLAND_DISPLAY:-}" && -z "${DISPLAY:-}" ]]; then
  echo "error: no host display; the nested backend needs one." >&2
  exit 1
fi

RUNDIR=$(mktemp -d "${XDG_RUNTIME_DIR:-/tmp}/bitui-run.XXXXXX")
LOG="$RUNDIR/compositor.log"
PGID=""

cleanup() {
  if [[ -n "$PGID" ]]; then
    kill -TERM "-$PGID" 2>/dev/null
    sleep 0.4
    kill -KILL "-$PGID" 2>/dev/null
  fi
  if [[ "${BITUI_KEEP_LOG:-0}" == "1" ]]; then
    echo "compositor log kept at $LOG" >&2
  else
    rm -rf "$RUNDIR"
  fi
}
trap cleanup EXIT INT TERM

# setsid gives the compositor its own process group, so killing the group
# takes any client it spawned with it.
setsid "$COMPOSITOR" >"$LOG" 2>&1 &
CHILD=$!
PGID=$CHILD

SOCKET=""
for _ in $(seq 1 100); do
  SOCKET=$(grep -oP 'WAYLAND_DISPLAY=\K\S+' "$LOG" 2>/dev/null | head -1 || true)
  [[ -n "$SOCKET" ]] && break
  kill -0 "$CHILD" 2>/dev/null || break
  sleep 0.1
done

if [[ -z "$SOCKET" ]]; then
  echo "error: compositor never reported a socket. Log:" >&2
  cat "$LOG" >&2
  exit 1
fi

WAYLAND_DISPLAY="$SOCKET" BITUI_COMPOSITOR_LOG="$LOG" "$@"
status=$?
exit $status
