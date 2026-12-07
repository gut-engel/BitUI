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

# The suite has no pointer to move, and the controls stay hidden until one
# comes near them, so it runs the compositor against a configuration of its
# own with them always out.
#
# The menu bar and the Dock are off for the window-management sections: they
# reserve strips of the screen, which every geometry assertion below would
# otherwise have to account for twice. They get a section of their own at the
# end, with a second compositor that has them on.
export BITUI_CONFIG="$RUNDIR/compositor.toml"
cat >"$BITUI_CONFIG" <<'CONFIG'
[appearance]
controls_reveal = "always"
panels = false
CONFIG

# ...and the configuration that other section uses.
PANELS_CONFIG="$RUNDIR/panels.toml"
cat >"$PANELS_CONFIG" <<'CONFIG'
[appearance]
controls_reveal = "always"
panels = true
CONFIG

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

# --- 4. exclusive zones, and the notch that docks into the menu bar --------

echo
echo "exclusive zones: a zoomed window, the menu bar, and the Dock"

# A panel of its own, held open while a window is zoomed under it.
with_panel() {  # with_panel <anchor> -> prints the zoomed window's size
  WAYLAND_DISPLAY="$SOCKET" "$PROBE" layer anchor="$1" height=28 exclusive=28 \
    timeout=12000 hold=10000 >"$RUNDIR/layer-$1.log" 2>&1 &
  local pid=$!
  sleep 1.5
  local out
  out=$(probe toplevel maximize=1 timeout=3000)
  kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null
  grep -oP 'TOPLEVEL-CONFIGURE \K[0-9]+x[0-9]+' <<<"$out" | tail -1
}

baseline=$(probe toplevel maximize=1 timeout=3000)
full=$(grep -oP 'TOPLEVEL-CONFIGURE \K[0-9]+x[0-9]+' <<<"$baseline" | tail -1)
say "zoomed with no panels: $full"
top=$(with_panel top)
say "zoomed under a 28px menu bar: $top"
bottom=$(with_panel bottom)
say "zoomed above a 28px Dock: $bottom"

full_h=${full#*x}; top_h=${top#*x}; bottom_h=${bottom#*x}

# A window's chrome hangs *above* its own top edge — the notch the four
# controls sit on — so with nothing at the top of the screen a zoomed window
# gets the output less that one band. Checking the absolute number, not just a
# difference, is what catches a path that reserves the band twice.
NOTCH=28
if (( full_h == OUTPUT_H - NOTCH )); then
  ok "a zoomed window fills the screen but for the band its controls need"
else
  bad "zoomed height is $full_h, expected $(( OUTPUT_H - NOTCH )): the output less the ${NOTCH}px control band"
fi

# The payoff of docking the notch into the bar: the band the controls need and
# the band the bar takes are the same band, so the menu bar is free. A bar
# that cost the window 28px on top of the notch would show up here as
# OUTPUT_H - 56.
if (( top_h == OUTPUT_H - NOTCH )); then
  ok "the menu bar costs it nothing, because its notch docks into the bar"
else
  bad "zoomed height under the menu bar is $top_h, expected $(( OUTPUT_H - NOTCH )): the notch should dock into the bar"
fi

# The Dock is at the other end, where no notch can help: its exclusive zone
# comes straight off the window.
if (( bottom_h == OUTPUT_H - NOTCH - 28 )); then
  ok "the Dock's 28px exclusive zone comes off the window in full"
else
  bad "zoomed height above the Dock is $bottom_h, expected $(( OUTPUT_H - NOTCH - 28 ))"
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
  # A later frame than the default: the window's edge colour is re-read a few
  # times a second, and the notch assertion below needs a frame from after the
  # first of those rounds.
  if BITUI_CAPTURE_FRAME=240 ./scripts/capture-frame.sh "$FRAME" -- "$PROBE" toplevel hold=25000 \
       >"$RUNDIR/capture.log" 2>&1 && [[ -s "$FRAME" ]]; then
    ok "a frame was rendered and read back off the GPU"

    # Where the controls must be, from the compiled-in defaults:
    #   placement_margin 24, control band 28,
    #   control diameter 12, gap 8, left margin 13.
    # The notch's own top-left is (24, 24), and the window's top edge is one
    # band lower, at y=52: the notch hangs above the window rather than over
    # it. So the first control's centre is (24 + 13 + 6, 24 + 8 + 6) and each
    # next one is 20px to the right. Three of them: RED, YELLOW, GREEN.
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

    assert_control "the 1st control (RED, close)"       43 38 "red"    "r > g + 40 && r > b + 40"
    assert_control "the 2nd control (YELLOW, minimize)" 63 38 "yellow" "r > 150 && g > 110 && b < 110"
    assert_control "the 3rd control (GREEN, zoom)"      83 38 "green"  "g > r + 20 && g > b + 20"
    # Where the fourth one used to be there is now notch, and then window:
    # RED closes, and RED held force-quits, so there is no grey button to
    # hit by mistake.
    assert_control "where the 4th control was"          95 38 \
      "the notch, not a fourth button" \
      "r > 0x50 && r < 0x70 && g > 0x50 && g < 0x70"

    # And this is the seamless part, the whole point of the design: the notch
    # is only as wide as the three controls need, so level with them and just
    # to their right there is no bar across the window — only the desktop.
    assert_control "beside the controls" 300 30 \
      "the desktop, not a bar across the window" \
      "r < 0x40 && g < 0x40 && b < 0x40"
    # The notch itself continues the window's own colour, which the
    # compositor reads back out of the rendered frame: that is what makes the
    # controls look grown out of the window rather than stuck above it. The
    # probe paints its surface mid grey (0x60), so a notch in the desktop's
    # colour here means the read-back is broken.
    assert_control "the notch" 75 28 \
      "painted in the window's own colour" \
      "r > 0x50 && r < 0x70 && g > 0x50 && g < 0x70"
    # The application's own surface, below the notch.
    assert_control "the window below the controls" 300 70 \
      "the application's own surface" "r > 0x50 && r < 0x70"
    # And above all of it there is nothing of BitUI's: the desktop.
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

# --- the desktop's own surfaces -------------------------------------------
#
# Everything above shares one compositor. These last sections need a second
# one — with the menu bar and the Dock turned on — and two nested
# compositors on one host contend for frames badly enough that neither
# answers reliably. So the suite's own compositor is stopped first, and
# these run with the host to themselves.

if [[ -n "$COMPOSITOR_PID" ]]; then
  kill -TERM "-$COMPOSITOR_PID" 2>/dev/null
  sleep 0.5
  kill -KILL "-$COMPOSITOR_PID" 2>/dev/null
  COMPOSITOR_PID=""
fi

# --- 6b. the menu bar and the Dock, in a real rendered frame ---------------
#
# Both are drawn by the compositor itself (`shell::panel`), so there is no
# process to ask whether they came up: the only honest check is the frame.

echo
echo "the desktop itself: the menu bar and the Dock"

if ! command -v ffmpeg >/dev/null; then
  say "SKIP  no ffmpeg, so the rendered frame cannot be decoded"
else
  PANEL_FRAME="$RUNDIR/panels.png"
  # The client has to outlive the frame being grabbed, and reading the glass
  # back makes these frames a little slower than the bare ones section 6
  # captures, so the probe is given an explicit lifetime rather than its
  # default one.
  if BITUI_CONFIG="$PANELS_CONFIG" BITUI_CAPTURE_FRAME=200 ./scripts/capture-frame.sh "$PANEL_FRAME" -- "$PROBE" toplevel timeout=30000 hold=25000 >"$RUNDIR/panels-capture.log" 2>&1 && [[ -s "$PANEL_FRAME" ]]; then
    ok "a frame with the panels in it was rendered"

    panel_pixel() { # <x> <y> -> "R G B"
      ffmpeg -v error -i "$PANEL_FRAME" -vf "crop=1:1:$1:$2" \
        -f rawvideo -pix_fmt rgb24 - 2>/dev/null | od -An -tu1 | tr -s ' ' | sed 's/^ //'
    }
    assert_pixel() { # <name> <x> <y> <what> <awk condition>
      local name=$1 x=$2 y=$3 what=$4 condition=$5
      local rgb; rgb=$(panel_pixel "$x" "$y")
      if [[ -n "$rgb" ]] && awk -v rgb="$rgb" "BEGIN{split(rgb,c,\" \"); r=c[1]; g=c[2]; b=c[3]; exit !($condition)}"; then
        ok "$name is $what"
      else
        bad "$name is not $what (rgb at $x,$y was \"$rgb\")"
      fi
    }

    # The ghost, at the left-hand end of the bar. Drawn in the glass's own
    # label colour, which over this desktop is near-white: nothing else in
    # that corner is.
    assert_pixel "the ghost in the menu bar" 21 13 \
      "drawn at the left-hand end" "r > 150 && g > 150 && b > 150"
    # ...and the bar it is on. Over a dark desktop the glass is dark too —
    # that is the point of it — so what says the bar is there is its edge:
    # the hairline along the bottom, darker than both the glass above it and
    # the desktop below.
    bar_rgb=$(panel_pixel 600 13)
    edge_rgb=$(panel_pixel 600 27)
    below_rgb=$(panel_pixel 600 40)
    if awk -v bar="$bar_rgb" -v edge="$edge_rgb" -v below="$below_rgb" 'BEGIN{split(bar,a," "); split(edge,b," "); split(below,c," "); exit !(b[1] < a[1] && b[1] < c[1])}'; then
      ok "the menu bar is a sheet with an edge, not a region of the desktop"
    else
      bad "no menu bar edge at y=27 (glass $bar_rgb, edge $edge_rgb, desktop $below_rgb)"
    fi

    # The clock, at the right-hand end.
    clock_found=no
    for x in $(seq $(( OUTPUT_W - 60 )) $(( OUTPUT_W - 10 ))); do
      for y in 8 10 12 14 16 18; do
        rgb=$(panel_pixel "$x" "$y")
        if awk -v rgb="$rgb" 'BEGIN{split(rgb,c," "); exit !(c[1] > 180 && c[2] > 180 && c[3] > 180)}'; then
          clock_found=yes; break 2
        fi
      done
    done
    if [[ "$clock_found" == yes ]]; then
      ok "the status area has something lit at the right-hand end"
    else
      bad "nothing was drawn where the clock goes"
    fi

    # The Dock: a pill centred along the bottom, one tile per window. With
    # one window open it is small, so the search is across the middle of the
    # screen rather than at a fixed point.
    dock_y=$(( OUTPUT_H - 45 ))
    dock_found=no
    for x in $(seq $(( OUTPUT_W / 2 - 40 )) 4 $(( OUTPUT_W / 2 + 40 ))); do
      rgb=$(panel_pixel "$x" "$dock_y")
      if awk -v rgb="$rgb" 'BEGIN{split(rgb,c," "); exit !(c[2] > c[1] + 20 && c[2] > c[3] + 20)}'; then
        dock_found=yes; break
      fi
    done
    if [[ "$dock_found" == yes ]]; then
      ok "the Dock has a tile in it for the open window"
    else
      bad "no Dock tile was found along the bottom of the screen"
    fi
  else
    bad "no frame with the panels could be captured"
    sed 's/^/       /' "$RUNDIR/panels-capture.log"
  fi
fi

# --- 6c. the menus and the Control Centre ---------------------------------
#
# They are the compositor's own surfaces, so they are opened the way the
# shell opens them — over D-Bus — and checked the only way a drawn thing can
# be: in the frame.

echo
echo "the menus and the Control Centre"

if ! command -v ffmpeg >/dev/null || ! command -v busctl >/dev/null \
     || [[ -z "${DBUS_SESSION_BUS_ADDRESS:-}" ]]; then
  say "SKIP  menus need ffmpeg and a session bus"
else
  MENU_FRAME="$RUNDIR/menu.png"
  MENU_RUN="$RUNDIR/menu-run"; mkdir -p "$MENU_RUN"
  MENU_PPM="$MENU_RUN/frame.ppm"
  # A bus name of its own: the suite's first compositor already owns
  # BitUI's, and a second process that cannot claim one would quietly send
  # its calls to the first.
  MENU_NAME="org.bitui.CompositorTest1"
  BITUI_CONFIG="$PANELS_CONFIG" BITUI_DBUS_NAME="$MENU_NAME" \
    BITUI_CAPTURE="$MENU_PPM,200" setsid "$COMPOSITOR" >"$MENU_RUN/log" 2>&1 &
  MENU_PGID=$!
  MENU_SOCKET=""
  for _ in $(seq 1 100); do
    MENU_SOCKET=$(grep -oP 'WAYLAND_DISPLAY=\K\S+' "$MENU_RUN/log" 2>/dev/null | head -1 || true)
    [[ -n "$MENU_SOCKET" ]] && break
    sleep 0.1
  done
  WAYLAND_DISPLAY="$MENU_SOCKET" "$PROBE" toplevel timeout=30000 hold=28000 \
    >"$MENU_RUN/client" 2>&1 &
  sleep 1.5

  MENU_BUS=(busctl --user call "$MENU_NAME" /org/bitui/Compositor1 org.bitui.Compositor1)
  if menu_error=$("${MENU_BUS[@]}" OpenMenu s window 2>&1); then
    ok "the Window menu opens over the shell interface"
  else
    bad "OpenMenu was refused: $menu_error"
  fi
  if ! "${MENU_BUS[@]}" OpenMenu s nonsense >/dev/null 2>&1; then
    ok "an unknown menu name is refused"
  else
    bad "OpenMenu accepted a menu that does not exist"
  fi

  for _ in $(seq 1 200); do [[ -s "$MENU_PPM" ]] && break; sleep 0.1; done
  if [[ -s "$MENU_PPM" ]] && ffmpeg -y -loglevel error -i "$MENU_PPM" -vf vflip "$MENU_FRAME"; then
    menu_pixel() { # <x> <y> -> "R G B"
      ffmpeg -v error -i "$MENU_FRAME" -vf "crop=1:1:$1:$2" \
        -f rawvideo -pix_fmt rgb24 - 2>/dev/null | od -An -tu1 | tr -s ' ' | sed 's/^ //'
    }
    # The menu hangs under the Window title, over the desktop: a sheet
    # several rows tall, lighter than the desktop behind it.
    # The sheet is the same material as the bar — dark over this desktop —
    # so it is measured against the desktop beside it rather than against a
    # fixed brightness.
    sheet=yes
    for y in 45 55 65 75; do
      on=$(menu_pixel 150 "$y")
      off=$(menu_pixel 1400 "$y")
      awk -v on="$on" -v off="$off" 'BEGIN{split(on,a," "); split(off,b," "); exit !(a[1] > b[1] + 2)}' \
        || { sheet=no; break; }
    done
    if [[ "$sheet" == yes ]]; then
      ok "the menu is a sheet hanging under its title"
    else
      bad "no menu sheet under the Window title (sheet $(menu_pixel 150 65) against desktop $(menu_pixel 1400 65))"
    fi
    # ...and its rows have text on them: something light inside the sheet.
    text=no
    for x in $(seq 110 1 230); do
      rgb=$(menu_pixel "$x" 52)
      if awk -v rgb="$rgb" 'BEGIN{split(rgb,c," "); exit !(c[1] > 170 && c[2] > 170)}'; then
        text=yes; break
      fi
    done
    [[ "$text" == yes ]] && ok "the menu has its rows written in it" \
                          || bad "the menu sheet is empty"
  else
    bad "no frame with a menu open could be captured"
  fi
  kill -TERM "-$MENU_PGID" 2>/dev/null; sleep 0.3; kill -KILL "-$MENU_PGID" 2>/dev/null
fi

# --- summary --------------------------------------------------------------

echo
printf '%d passed, %d failed\n' "$pass" "$fail"
(( fail == 0 )) || exit 1
