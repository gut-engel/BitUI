#!/usr/bin/env bash
# Run BitUI on the hardware: the DRM/KMS backend, on a real TTY.
#
#   sudo ./scripts/run-tty.sh                 # compositor, shell, and an app
#   sudo ./scripts/run-tty.sh ghostty foot    # ...with exactly these apps
#   sudo BITUI_DRM_CARD=1 ./scripts/run-tty.sh
#
# Switch to a TTY first: Ctrl+Alt+F3, log in, then run this from there.
# Quit with Super+Shift+E.
#
# Root, because modesetting needs DRM master and BitUI has no seat manager
# yet: that arrives with the login manager (ROADMAP M8), and with it
# unprivileged start-up and VT switching. Until then, switching away from
# BitUI's VT and back is not supported — quit first.
set -uo pipefail
cd "$(dirname "$0")/.."

if [[ -n "${WAYLAND_DISPLAY:-}" || -n "${DISPLAY:-}" ]]; then
  echo "error: this is a graphical session (WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-}, DISPLAY=${DISPLAY:-})." >&2
  echo "       BitUI cannot take the display from it. Switch to a TTY: Ctrl+Alt+F3." >&2
  echo "       To try BitUI inside this session instead: scripts/try-bitui.sh" >&2
  exit 1
fi

if [[ $EUID -ne 0 ]]; then
  echo "error: the DRM/KMS backend needs DRM master, so run this with sudo." >&2
  exit 1
fi

export XDG_RUNTIME_DIR="/run/user/$EUID"
mkdir -p "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"

# Built as the user who owns the checkout, not as root: a root-owned target
# directory makes every later build fail with a permission error.
OWNER=$(stat -c %U .)
echo "building (as $OWNER)..."
if [[ "$OWNER" != "root" ]]; then
  sudo -u "$OWNER" cargo build --release || exit 1
else
  cargo build --release || exit 1
fi

LOG="$XDG_RUNTIME_DIR/bitui-tty.log"
echo "starting BitUI on the display; log: $LOG"

BITUI_BACKEND=drm \
BITUI_LOG="${BITUI_LOG:-info,bitui_compositor=debug}" \
  ./target/release/bitui-compositor >"$LOG" 2>&1 &
COMPOSITOR_PID=$!

cleanup() {
  kill -- -"$COMPOSITOR_PID" 2>/dev/null || kill "$COMPOSITOR_PID" 2>/dev/null
}
trap cleanup EXIT INT TERM

SOCKET=""
for _ in $(seq 1 100); do
  SOCKET=$(grep -oP 'WAYLAND_DISPLAY=\K\S+' "$LOG" 2>/dev/null | head -1 || true)
  [[ -n "$SOCKET" ]] && break
  kill -0 "$COMPOSITOR_PID" 2>/dev/null || break
  sleep 0.1
done

if ! kill -0 "$COMPOSITOR_PID" 2>/dev/null; then
  echo "the compositor did not start:" >&2
  cat "$LOG" >&2
  exit 1
fi
[[ -n "$SOCKET" ]] || { echo "the compositor never reported a socket:" >&2; cat "$LOG" >&2; exit 1; }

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

[[ -x shell/build/bitui-shell ]] && run_inside ./shell/build/bitui-shell

if [[ $# -gt 0 ]]; then
  apps=("$@")
else
  apps=()
  for candidate in ghostty foot alacritty kitty konsole; do
    command -v "$candidate" >/dev/null && { apps+=("$candidate"); break; }
  done
fi
for app in "${apps[@]}"; do
  run_inside "$app"
done

wait "$COMPOSITOR_PID"
