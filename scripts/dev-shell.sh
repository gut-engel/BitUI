#!/usr/bin/env bash
# Run BitUI compositor with the shell (menu bar) nested in current session.
#
#   scripts/dev-shell.sh                # BitUI with compositor + shell
#   scripts/dev-shell.sh konsole        # BitUI with compositor + shell + apps
#
# Close the BitUI window, or press Ctrl+C here, to stop everything.
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ -z "${WAYLAND_DISPLAY:-}" && -z "${DISPLAY:-}" ]]; then
  echo "error: no WAYLAND_DISPLAY or DISPLAY; the nested backend needs a host session." >&2
  exit 1
fi

# Build both compositor and shell
cargo build --release --manifest-path compositor/Cargo.toml 2>&1 | grep -vE '^\s*(Compiling|Finished)' || true

cmake -B shell/build -S shell -DCMAKE_BUILD_TYPE=Release 2>&1 | grep -vE '^\s*(--|Configuring|Generating)' || true
cmake --build shell/build --parallel 2>&1 | grep -vE '^\s*(\[|Built|AutoMoc|Generating|Building|Linking|Could NOT)' || true

LOG=$(mktemp "${XDG_RUNTIME_DIR:-/tmp}/bitui-shell.XXXXXX.log")

BITUI_LOG="${BITUI_LOG:-info,bitui_compositor=debug}" \
  ./target/release/bitui-compositor >"$LOG" 2>&1 &
COMPOSITOR_PID=$!

cleanup() {
  kill -- -"$COMPOSITOR_PID" 2>/dev/null || kill "$COMPOSITOR_PID" 2>/dev/null || true
}
trap cleanup EXIT

SOCKET=""
for _ in $(seq 1 100); do
  SOCKET=$(grep -oP 'WAYLAND_DISPLAY=\K\S+' "$LOG" 2>/dev/null | head -1 || true)
  [[ -n "$SOCKET" ]] && break
  kill -0 "$COMPOSITOR_PID" 2>/dev/null || { echo "compositor died:" >&2; cat "$LOG" >&2; exit 1; }
  sleep 0.1
done
[[ -n "$SOCKET" ]] || { echo "compositor never reported a socket:" >&2; cat "$LOG" >&2; exit 1; }

run_inside() {
  WAYLAND_DISPLAY="$SOCKET" \
  XDG_CURRENT_DESKTOP=BitUI \
  QT_QPA_PLATFORM=wayland \
  GDK_BACKEND=wayland \
  MALLOC_ARENA_MAX=2 \
  MOZ_ENABLE_WAYLAND=1 \
  GTK_CSD=0 \
    setsid "$@" >>"$LOG" 2>&1 &
}

# Start the shell
echo "  starting bitui-shell"
run_inside ./shell/build/bitui-shell
sleep 0.5

if [[ $# -gt 0 ]]; then
  apps=("$@")
else
  apps=()
  for candidate in zen-browser ghostty foot alacritty kitty nautilus gedit; do
    command -v "$candidate" >/dev/null && apps+=("$candidate")
    (( ${#apps[@]} >= 2 )) && break
  done
fi

for app in "${apps[@]}"; do
  echo "  opening $app"
  run_inside "$app"
  sleep 0.4
done

# Always open the probe as well
run_inside ./target/release/bitui-probe toplevel hold=86400000

cat <<EOF

BitUI is running in the window that just opened.

  the four controls   top-left of every window, in BitUI order
                       RED force-quit · GREY close · YELLOW minimize · GREEN zoom
                       their symbols appear when the pointer comes near them
  move a window       hold Super and drag it, anywhere on the window
  resize a window     hold Super and drag with the right button,
                       or drag the window's very edge
  switch windows      Alt+Tab
  stop                close the BitUI window, or press Ctrl+C here

  log: $LOG
EOF

wait "$COMPOSITOR_PID"