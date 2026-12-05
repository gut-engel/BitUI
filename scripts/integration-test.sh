#!/usr/bin/env bash
# BitUI integration tests.
#
# Starts a real compositor, connects real Wayland clients to it with
# `bitui-probe`, and asserts on what the compositor actually told them. These
# are the tests that `cargo test` cannot write: they need a running
# compositor, a display and a GPU.
#
#   scripts/integration-test.sh          # run them all
#   scripts/integration-test.sh -v       # show each probe's full output
#
# Exit status is 0 only if every assertion held.
set -uo pipefail
cd "$(dirname "$0")/.."

VERBOSE=0
[[ "${1:-}" == "-v" ]] && VERBOSE=1

COMPOSITOR=./target/release/bitui-compositor
PROBE=./target/release/bitui-probe
RUNDIR=$(mktemp -d "${XDG_RUNTIME_DIR:-/tmp}/bitui-itest.XXXXXX")
LOG="$RUNDIR/compositor.log"
SOCKET=""
COMPOSITOR_PID=""

pass=0; fail=0

# The compositor runs in its own process group so that killing the group takes
# every client with it. Without this, a probe started with `hold=` outlives the
# run and leaves a window on the developer's desktop.
cleanup() {
  if [[ -n "$COMPOSITOR_PID" ]]; then
    kill -TERM "-$COMPOSITOR_PID" 2>/dev/null
    sleep 0.3
    kill -KILL "-$COMPOSITOR_PID" 2>/dev/null
  fi
  # Belt and braces: anything of ours still alive, whatever started it.
  ./scripts/stop-all.sh >/dev/null 2>&1
  rm -rf "$RUNDIR"
}
trap cleanup EXIT INT TERM

say()  { printf '  %s\n' "$*"; }
ok()   { printf '  \033[32mPASS\033[0m %s\n' "$*"; pass=$((pass+1)); }
bad()  { printf '  \033[31mFAIL\033[0m %s\n' "$*"; fail=$((fail+1)); }

# assert_contains <description> <expected substring> <actual text>
assert_contains() {
  local what=$1 want=$2 got=$3
  if grep -qF -- "$want" <<<"$got"; then
    ok "$what"
  else
    bad "$what"
    printf '       expected to find: %s\n' "$want"
    printf '       in:\n%s\n' "$(sed 's/^/         /' <<<"$got")"
  fi
}

assert_not_contains() {
  local what=$1 want=$2 got=$3
  if grep -qF -- "$want" <<<"$got"; then
    bad "$what"
    printf '       did not expect: %s\n' "$want"
  else
    ok "$what"
  fi
}

probe() {  # probe <args...> -> stdout
  local out
  out=$(WAYLAND_DISPLAY="$SOCKET" timeout 20 "$PROBE" "$@" 2>&1)
  [[ $VERBOSE -eq 1 ]] && sed 's/^/       | /' <<<"$out" >&2
  printf '%s' "$out"
}

# --- build and start -------------------------------------------------------

if [[ ! -x "$COMPOSITOR" || ! -x "$PROBE" ]]; then
  echo "building..."
  cargo build --release --quiet || { echo "build failed"; exit 1; }
fi

if [[ -z "${WAYLAND_DISPLAY:-}" && -z "${DISPLAY:-}" ]]; then
  echo "SKIP: no host display; the nested backend needs one."
  echo "      (A headless backend for CI is tracked in ROADMAP.md M1.)"
  exit 0
fi

echo "starting compositor..."
setsid "$COMPOSITOR" >"$LOG" 2>&1 &
COMPOSITOR_PID=$!

for _ in $(seq 1 100); do
  SOCKET=$(grep -oP 'WAYLAND_DISPLAY=\K\S+' "$LOG" 2>/dev/null | head -1 || true)
  [[ -n "$SOCKET" ]] && break
  kill -0 "$COMPOSITOR_PID" 2>/dev/null || { echo "compositor died:"; cat "$LOG"; exit 1; }
  sleep 0.1
done
[[ -z "$SOCKET" ]] && { echo "compositor never reported a socket:"; cat "$LOG"; exit 1; }
say "compositor on $SOCKET (pid $COMPOSITOR_PID)"

# --- 1. the protocols the shell depends on ---------------------------------

echo
echo "globals: protocols BitUI's shell needs"
out=$(probe globals)
for iface in wl_compositor wl_shm wl_seat wl_output xdg_wm_base zwlr_layer_shell_v1 \
             zxdg_decoration_manager_v1 wl_data_device_manager \
             zwp_primary_selection_device_manager_v1 ext_foreign_toplevel_list_v1; do
  assert_contains "advertises $iface" "GLOBAL $iface" "$out"
done

# --- 2. xdg-shell: a window maps, is configured, and is composited ---------

echo
echo "xdg-shell: a window maps and is actually presented"
out=$(probe toplevel timeout=3000)
assert_contains "window is configured"            "TOPLEVEL-CONFIGURE" "$out"
assert_contains "BitUI draws the decorations"     "TOPLEVEL-DECORATION Server" "$out"
assert_contains "the client's buffer is drawn"    "TOPLEVEL-DRAWN" "$out"
assert_contains "the compositor presents a frame" "TOPLEVEL-PRESENTED" "$out"
assert_contains "probe reports success"           "OK" "$out"
# A window whose buffer size was never recorded has a zero-sized bounding box,
# so it is never placed and the renderer has nothing to import. Asserting the
# configured size came back non-zero catches that; frame callbacks alone do
# not, because they are sent whether or not anything was composited.
assert_not_contains "window is not zero-sized"    "TOPLEVEL-CONFIGURE 0x0" "$out"

# --- 3. layer-shell: the surface type the whole shell is built from --------

echo
echo "layer-shell: a menu-bar-shaped surface maps and keeps getting frames"
out=$(probe layer anchor=top height=28 exclusive=28 timeout=4000 hold=900)
assert_contains "layer surface is configured"      "LAYER-CONFIGURE" "$out"
assert_contains "it spans the anchored edge"       "LAYER-CONFIGURE 1600x28" "$out"
assert_contains "its buffer is drawn"              "LAYER-DRAWN" "$out"
# A surface that never gets a frame callback draws once and then freezes,
# which for the Dock means an animation that stops dead.
assert_contains "it receives frame callbacks"      "LAYER-PRESENTED" "$out"

# --- 4. exclusive zones: the menu bar must shrink the window area ----------

echo
echo "exclusive zones: a zoomed window must sit below the menu bar"
baseline=$(probe toplevel maximize=1 timeout=3000)
full=$(grep -oP 'TOPLEVEL-CONFIGURE \K[0-9]+x[0-9]+' <<<"$baseline" | tail -1)
say "zoomed with no panels: $full"

WAYLAND_DISPLAY="$SOCKET" "$PROBE" layer anchor=top height=28 exclusive=28 \
  timeout=12000 hold=10000 >"$RUNDIR/layer.log" 2>&1 &
LAYER_PID=$!
sleep 1.5

zoned=$(probe toplevel maximize=1 timeout=3000)
constrained=$(grep -oP 'TOPLEVEL-CONFIGURE \K[0-9]+x[0-9]+' <<<"$zoned" | tail -1)
say "zoomed with a 28px exclusive zone: $constrained"

kill "$LAYER_PID" 2>/dev/null; wait "$LAYER_PID" 2>/dev/null

full_h=${full#*x}; constrained_h=${constrained#*x}
if [[ -n "$full_h" && -n "$constrained_h" ]] \
   && (( full_h - constrained_h == 28 )); then
  ok "the exclusive zone shrinks the zoom area by exactly 28px"
else
  bad "exclusive zone not honoured (${full_h:-?} -> ${constrained_h:-?}, expected a 28px difference)"
fi

# --- 5. the window list the Dock and menu bar will read -------------------

echo
echo "foreign-toplevel-list: the window list other processes can see"
WAYLAND_DISPLAY="$SOCKET" "$PROBE" toplevel timeout=12000 hold=10000 \
  >"$RUNDIR/held.log" 2>&1 &
HELD_PID=$!
sleep 1.5
out=$(probe toplevels timeout=2500)
kill "$HELD_PID" 2>/dev/null; wait "$HELD_PID" 2>/dev/null

assert_contains "an open window appears in the list" "TOPLEVEL-LISTED" "$out"
assert_contains "with its app-id"                    'app_id="org.bitui.Probe"' "$out"

# --- 6. the compositor survived it all -----------------------------------

echo
echo "stability"
if kill -0 "$COMPOSITOR_PID" 2>/dev/null; then
  ok "compositor still running after every test"
else
  bad "compositor died during the run"
fi

clean_log=$(sed 's/\x1b\[[0-9;]*m//g' "$LOG")
assert_not_contains "no panics" "panicked" "$clean_log"
# One EGL_BAD_SURFACE on the first frame is expected and documented
# (docs/BUILDING.md); more than one means something is wrong.
egl_errors=$(grep -c "BAD_SURFACE" <<<"$clean_log" || true)
if (( egl_errors <= 1 )); then
  ok "no unexpected EGL errors ($egl_errors, at most 1 expected on first frame)"
else
  bad "$egl_errors EGL errors; only the first-frame buffer-age one is expected"
fi

# --- memory ---------------------------------------------------------------

echo
echo "memory (ARCHITECTURE.md §11)"
if ./scripts/measure-memory.sh >"$RUNDIR/mem.log" 2>&1; then
  ok "inside the memory budget"
else
  bad "over the memory budget"
fi
sed 's/^/       /' "$RUNDIR/mem.log"

# --- summary --------------------------------------------------------------

echo
printf '%d passed, %d failed\n' "$pass" "$fail"
(( fail == 0 )) || exit 1
