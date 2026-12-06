#!/usr/bin/env bash
# Render one real frame of BitUI and save it as a PNG.
#
#   scripts/capture-frame.sh out.png                       # empty desktop
#   scripts/capture-frame.sh out.png -- bitui-probe toplevel hold=6000
#
# Starts a compositor, runs the client given after `--` inside it, reads one
# frame back out of the GPU (`BITUI_CAPTURE`), and converts it to PNG with
# ffmpeg. This is how the drawing milestones are checked against a real frame
# instead of against a description of one.
set -uo pipefail
cd "$(dirname "$0")/.."

OUT=${1:-}
if [[ -z "$OUT" ]]; then
  echo "usage: $0 <out.png> [-- <client> [args...]]" >&2
  exit 2
fi
shift
[[ "${1:-}" == "--" ]] && shift

command -v ffmpeg >/dev/null || { echo "error: ffmpeg is needed to convert the frame" >&2; exit 1; }

COMPOSITOR=./target/release/bitui-compositor
[[ -x "$COMPOSITOR" ]] || cargo build --release -p bitui-compositor --quiet || exit 1

if [[ -z "${WAYLAND_DISPLAY:-}" && -z "${DISPLAY:-}" ]]; then
  echo "error: no host display; the nested backend needs one." >&2
  exit 1
fi

RUNDIR=$(mktemp -d "${XDG_RUNTIME_DIR:-/tmp}/bitui-capture.XXXXXX")
LOG="$RUNDIR/compositor.log"
PPM="$RUNDIR/frame.ppm"
PGID=""

cleanup() {
  if [[ -n "$PGID" ]]; then
    kill -TERM "-$PGID" 2>/dev/null
    sleep 0.3
    kill -KILL "-$PGID" 2>/dev/null
  fi
  [[ "${BITUI_KEEP_LOG:-0}" == "1" ]] && echo "log kept at $LOG" >&2 || rm -rf "$RUNDIR"
}
trap cleanup EXIT INT TERM

# Which frame to grab. The default is three seconds in, which is plenty for a
# test client that maps immediately; a real application that takes a while to
# start needs more, so BITUI_CAPTURE_FRAME overrides it. A browser wants
# something like 1900 — thirty seconds.
FRAME=${BITUI_CAPTURE_FRAME:-180}
BITUI_CAPTURE="$PPM,$FRAME" setsid "$COMPOSITOR" >"$LOG" 2>&1 &
PGID=$!

SOCKET=""
for _ in $(seq 1 100); do
  SOCKET=$(grep -oP 'WAYLAND_DISPLAY=\K\S+' "$LOG" 2>/dev/null | head -1 || true)
  [[ -n "$SOCKET" ]] && break
  kill -0 "$PGID" 2>/dev/null || break
  sleep 0.1
done
if [[ -z "$SOCKET" ]]; then
  echo "error: compositor never reported a socket. Log:" >&2
  cat "$LOG" >&2
  exit 1
fi

if [[ $# -gt 0 ]]; then
  WAYLAND_DISPLAY="$SOCKET" "$@" >"$RUNDIR/client.log" 2>&1 &
fi

# How long to wait for that frame. The compositor runs at about sixty frames
# a second, so the wait has to scale with the frame asked for: a fixed limit
# silently fails for any frame beyond it, and the failure looks exactly like
# the client never starting.
DEADLINE=$(( FRAME / 6 + 150 ))
for _ in $(seq 1 "$DEADLINE"); do
  [[ -s "$PPM" ]] && break
  kill -0 "$PGID" 2>/dev/null || break
  sleep 0.1
done

if [[ ! -s "$PPM" ]]; then
  echo "error: no frame was captured. Compositor log:" >&2
  cat "$LOG" >&2
  [[ -f "$RUNDIR/client.log" ]] && { echo "Client log:" >&2; cat "$RUNDIR/client.log" >&2; }
  exit 1
fi

# GL renders bottom-up, so the read-back frame arrives upside down; flip it so
# the PNG looks like the screen did.
ffmpeg -y -loglevel error -i "$PPM" -vf vflip "$OUT" || exit 1
echo "wrote $OUT"
