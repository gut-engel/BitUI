#!/usr/bin/env bash
# Report whether this machine can build and run BitUI.
# Regenerates the facts recorded in docs/ENVIRONMENT.md.
set -uo pipefail

ok=0; missing=0
sec() { printf '\n== %s ==\n' "$1"; }
have() {
  printf '  %-22s ' "$1"
  if command -v "$1" >/dev/null 2>&1; then
    printf '%s\n' "$(${1} --version 2>&1 | head -1)"; ok=$((ok+1))
  else
    printf 'MISSING\n'; missing=$((missing+1))
  fi
}
lib() {
  printf '  %-22s ' "$1"
  if v=$(pkg-config --modversion "$1" 2>/dev/null); then
    printf '%s\n' "$v"; ok=$((ok+1))
  else
    printf 'MISSING\n'; missing=$((missing+1))
  fi
}

sec "Host"
printf '  %-22s %s\n' "os" "$(. /etc/os-release 2>/dev/null && echo "$PRETTY_NAME")"
printf '  %-22s %s\n' "kernel" "$(uname -r)"
printf '  %-22s %s\n' "arch" "$(uname -m)"
printf '  %-22s %s\n' "session" "${XDG_SESSION_TYPE:-unknown}"
if [[ "$(uname -s)" != "Linux" ]]; then
  printf '\n  NOTE: BitUI targets Linux. On a non-Linux host, use a Linux\n'
  printf '        container or VM for builds — see docs/BUILDING.md.\n'
fi

sec "Build tools"
for t in rustc cargo git cmake ninja pkg-config; do have "$t"; done
printf '  %-22s ' "qmake6"
command -v qmake6 >/dev/null 2>&1 && qmake6 -query QT_VERSION || echo MISSING

sec "Compositor libraries"
for l in wayland-server wayland-client wayland-protocols libinput libudev \
         xkbcommon gbm libdrm egl pixman-1 dbus-1; do lib "$l"; done
printf '  %-22s ' "libseat"
pkg-config --modversion libseat 2>/dev/null || echo "MISSING (needed for bare-TTY, not nested dev)"

sec "Shell libraries"
for l in Qt6Core Qt6Quick Qt6Qml Qt6Widgets Qt6WaylandClient; do lib "$l"; done

sec "Runtime"
printf '  %-22s ' "Xwayland"
command -v Xwayland >/dev/null 2>&1 && echo present || echo "MISSING (needed for X11 app support)"

printf '\n%d present, %d missing\n' "$ok" "$missing"
