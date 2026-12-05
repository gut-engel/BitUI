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
  [[ -n "${BITUI_KEEP_RUNDIR:-}" ]] || rm -rf "$RUNDIR"
  [[ -z "${BITUI_KEEP_RUNDIR:-}" ]] || echo "run dir kept at $RUNDIR"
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
# The nested backend's output is as big as whatever host window it opened in,
# so later assertions measure against this rather than a hard-coded size.
OUTPUT_W=$(grep -oP '^OUTPUT \S+ \K[0-9]+' <<<"$out" | head -1)
OUTPUT_H=$(grep -oP '^OUTPUT \S+ [0-9]+x\K[0-9]+' <<<"$out" | head -1)
say "output is ${OUTPUT_W}x${OUTPUT_H}"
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
# The nested backend's output is as big as the host window it opened in, so
# the test asks for the size the compositor reports rather than a fixed one.
layer_size=$(grep -oP 'LAYER-CONFIGURE \K[0-9]+x[0-9]+' <<<"$out" | tail -1)
if [[ "$layer_size" == "${OUTPUT_W}x28" ]]; then
  ok "it spans the anchored edge (${OUTPUT_W}px) at the height it asked for"
else
  bad "anchored layer is ${layer_size:-?}, expected ${OUTPUT_W}x28"
fi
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

# BitUI reserves no space for its controls, so a zoomed window gets the whole
# work area and its controls sit on its own top-left corner. Checking the
# absolute numbers, not just the difference, is what catches a path that
# silently reintroduces an inset: the difference above stays right even when
# both sizes are wrong.
if (( full_h == OUTPUT_H )); then
  ok "a zoomed window fills the work area exactly, with nothing reserved above it"
else
  bad "zoomed height is $full_h, expected the full work area, $OUTPUT_H"
fi
if (( constrained_h == OUTPUT_H - 28 )); then
  ok "and gives up exactly the panel's 28px when there is one"
else
  bad "zoomed height under a panel is $constrained_h, expected $(( OUTPUT_H - 28 ))"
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

# --- 6. the frame BitUI actually draws ------------------------------------
#
# Everything above asks the compositor what it told a client. This section
# asks the GPU what BitUI put on the screen: it renders a real frame, reads it
# back (`BITUI_CAPTURE`) and samples the pixels where the four window controls
# must be. It is the only assertion in the suite that covers the whole path —
# geometry, painting, texture upload and compositing — at once.

echo
echo "window controls: the four controls, in a real rendered frame"

if ! command -v ffmpeg >/dev/null; then
  say "SKIP  no ffmpeg, so the rendered frame cannot be decoded"
else
  FRAME="$RUNDIR/frame.png"
  if ./scripts/capture-frame.sh "$FRAME" -- "$PROBE" toplevel hold=25000 \
       >"$RUNDIR/capture.log" 2>&1 && [[ -s "$FRAME" ]]; then
    ok "a frame was rendered and read back off the GPU"

    # Where the controls must be, from the compiled-in defaults:
    #   placement_margin 24, control band 28,
    #   control diameter 12, gap 8, left margin 13.
    # The window's own top-left is (24, 24) — BitUI reserves nothing above it —
    # so the first control's centre is (24 + 13 + 6, 24 + 8 + 6) and each next
    # one is 20px to the right.
    pixel() { # <x> <y> -> "R G B"
      ffmpeg -v error -i "$FRAME" -vf "crop=1:1:$1:$2" \
        -f rawvideo -pix_fmt rgb24 - 2>/dev/null | od -An -tu1 | tr -s ' ' | sed 's/^ //'
    }

    assert_control() { # <name> <x> <y> <test description> <awk condition>
      local name=$1 x=$2 y=$3 what=$4 condition=$5
      local rgb; rgb=$(pixel "$x" "$y")
      if [[ -n "$rgb" ]] && awk -v rgb="$rgb" "BEGIN{split(rgb,c,\" \"); r=c[1]; g=c[2]; b=c[3]; exit !($condition)}"; then
        ok "$name is $what"
      else
        bad "$name is not $what (rgb at $x,$y was \"${rgb:-nothing}\")"
      fi
    }

    assert_control "the 1st control (RED, force kill)"  43 38 "red"    "r > g + 40 && r > b + 40"
    assert_control "the 2nd control (GREY, close)"      63 38 "grey"   "r - b < 25 && b - r < 25 && r > 150"
    assert_control "the 3rd control (YELLOW, minimize)" 83 38 "yellow" "r > 150 && g > 110 && b < 110"
    assert_control "the 4th control (GREEN, zoom)"     103 38 "green"  "g > r + 20 && g > b + 20"

    # And this is the seamless part, the whole point of the design: level with
    # the controls, just to their right, there is no bar — only the
    # application's own surface, which the probe paints mid grey (0x60).
    assert_control "the window beside the controls" 300 30 \
      "the application's own surface, with no bar behind the controls" \
      "r > 0x50 && r < 0x70 && g > 0x50 && g < 0x70"
    # The same colour further down, to show the first sample was the client
    # rather than a coincidence.
    assert_control "the window below the controls" 300 70 \
      "the same application surface" "r > 0x50 && r < 0x70"
    # And above the window there is nothing of BitUI's: the desktop.
    assert_control "above the window" 300 10 "not a titlebar" "r < 0x40 || r > 0x80"
  else
    bad "no frame could be captured"
    sed 's/^/       /' "$RUNDIR/capture.log"
  fi
fi

# --- 7. the interface the shell drives the compositor through --------------
#
# This is also how a window control gets activated without a human: the D-Bus
# call goes through `activate_control`, the same function a release over a
# control calls. What is still not covered is the pointer path itself, which
# needs synthetic input (ROADMAP M1).

echo
echo "D-Bus: the window list and actions the shell needs"

BUS=(busctl --user call org.bitui.Compositor1 /org/bitui/Compositor1 org.bitui.Compositor1)

if ! command -v busctl >/dev/null || [[ -z "${DBUS_SESSION_BUS_ADDRESS:-}" ]]; then
  say "SKIP  no session bus, so the shell interface cannot be exercised"
elif ! bus_error=$("${BUS[@]}" ListWindows 2>&1); then
  bad "the compositor did not claim org.bitui.Compositor1: $bus_error"
else
  ok "the compositor serves org.bitui.Compositor1"

  WAYLAND_DISPLAY="$SOCKET" "$PROBE" toplevel timeout=25000 hold=22000 \
    >"$RUNDIR/dbus-probe.log" 2>&1 &
  DBUS_PID=$!
  sleep 1.5

  listed=$("${BUS[@]}" ListWindows 2>/dev/null || true)
  assert_contains "an open window is listed with its app-id" 'org.bitui.Probe' "$listed"
  id=$(grep -oP 'a\(ussubbb\) 1 \K[0-9]+' <<<"$listed" || true)

  if [[ -z "$id" ]]; then
    bad "no window id in the list: $listed"
  else
    ok "it has an id the shell can act on ($id)"

    # Each control, driven the same way a click drives it.
    "${BUS[@]}" ActivateControl us "$id" zoom >/dev/null 2>&1
    sleep 0.6
    if [[ $("${BUS[@]}" ListWindows 2>/dev/null) == *"true false true"* ]]; then
      ok "GREEN zooms the window"
    else
      bad "GREEN did not zoom it: $("${BUS[@]}" ListWindows 2>/dev/null)"
    fi

    "${BUS[@]}" ActivateControl us "$id" minimize >/dev/null 2>&1
    sleep 0.6
    if [[ $("${BUS[@]}" ListWindows 2>/dev/null) == *"false true true"* ]]; then
      ok "YELLOW minimizes it, and it stays in the list for the Dock"
    else
      bad "YELLOW did not minimize it: $("${BUS[@]}" ListWindows 2>/dev/null)"
    fi

    "${BUS[@]}" ActivateWindow u "$id" >/dev/null 2>&1
    sleep 0.6
    if [[ $("${BUS[@]}" ListWindows 2>/dev/null) == *"true false true"* ]]; then
      ok "and the Dock can bring it back"
    else
      bad "a minimized window could not be reactivated"
    fi

    "${BUS[@]}" ActivateControl us "$id" close >/dev/null 2>&1
    sleep 1
    if [[ $("${BUS[@]}" ListWindows 2>/dev/null) == *"a(ussubbb) 0"* ]]; then
      ok "GREY closes it"
    else
      bad "GREY did not close it: $("${BUS[@]}" ListWindows 2>/dev/null)"
    fi

    # A typo in a shell must never be guessed at, least of all into a kill.
    # (Captured rather than piped: `pipefail` would make busctl's non-zero
    # exit — which is the point of the test — fail the pipeline.)
    refusal=$("${BUS[@]}" ActivateControl us "$id" explode 2>&1 || true)
    if [[ "$refusal" == *"unknown control"* ]]; then
      ok "an unknown control name is refused rather than guessed at"
    else
      bad "an unknown control name was not refused: $refusal"
    fi
  fi

  kill "$DBUS_PID" 2>/dev/null; wait "$DBUS_PID" 2>/dev/null
fi

# --- 8. the compositor survived it all -----------------------------------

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
