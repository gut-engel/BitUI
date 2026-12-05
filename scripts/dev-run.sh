#!/usr/bin/env bash
# Run BitUI nested inside the current Wayland session, optionally launching a
# client inside it. This is the normal development loop: full compositor, real
# clients, no VM, and a crash costs a window rather than your session.
#
#   scripts/dev-run.sh                 # just the compositor
#   scripts/dev-run.sh konsole         # compositor + a client inside it
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ -z "${WAYLAND_DISPLAY:-}" && -z "${DISPLAY:-}" ]]; then
  echo "error: no WAYLAND_DISPLAY or DISPLAY; the nested backend needs a host session." >&2
  exit 1
fi

cargo build --release --manifest-path compositor/Cargo.toml

LOG=$(mktemp "${XDG_RUNTIME_DIR:-/tmp}/bitui-dev.XXXXXX.log")
echo "compositor log: $LOG"

BITUI_LOG="${BITUI_LOG:-info}" ./compositor/target/release/bitui-compositor >"$LOG" 2>&1 &
COMPOSITOR_PID=$!
trap 'kill $COMPOSITOR_PID 2>/dev/null || true' EXIT

# Wait for the compositor to advertise its socket.
SOCKET=""
for _ in $(seq 1 100); do
  SOCKET=$(grep -oP 'WAYLAND_DISPLAY=\K\S+' "$LOG" 2>/dev/null | head -1 || true)
  [[ -n "$SOCKET" ]] && break
  sleep 0.1
done

if [[ -z "$SOCKET" ]]; then
  echo "error: compositor did not report a socket. Log:" >&2
  cat "$LOG" >&2
  exit 1
fi
echo "BitUI listening on $SOCKET"

if [[ $# -gt 0 ]]; then
  echo "launching client inside BitUI: $*"
  WAYLAND_DISPLAY="$SOCKET" \
  XDG_CURRENT_DESKTOP=BitUI \
  QT_QPA_PLATFORM=wayland \
  GDK_BACKEND=wayland \
  MALLOC_ARENA_MAX=2 \
    "$@" &
fi

wait $COMPOSITOR_PID
