# Where this branch is

Working notes for the uncommitted work: the desktop's own surfaces — the menu
bar, the Dock, the menus and the Control Centre — the DRM/KMS backend, the
notch above the window, and the decoration negotiation. Everything below was
checked by running it, not by reading it.

## State

| | |
|---|---|
| `cargo test` | 271 pass |
| `scripts/integration-test.sh` | 55 pass, 0 fail |
| Nested backend | works; clean log (one documented first-frame EGL message) |
| DRM/KMS backend | builds and selects the right card; **not yet run on a TTY** |
| Memory | compositor OWN 23 MB against a 25 MB ceiling |

Run `./scripts/stop-all.sh` before the suite. Two nested compositors on one
host contend for frames badly enough that neither answers in time, and a
leftover one from an earlier run looks exactly like a compositor that hangs.

## The desktop itself

`compositor/src/shell/panel/` — the menu bar, the Dock, the menus and the
Control Centre, all drawn by the compositor on the CPU and uploaded once,
like the window controls. Not a client: nothing can cover them, imitate them,
or outlive them.

- **Material**: Big Sur frosted glass, not Liquid Glass. What is behind each
  panel is read back out of the rendered frame every 50 ms, averaged down to
  a few dozen cells, lifted slightly in colour and pushed under a strong
  tint (`shell/panel/backdrop.rs`, `backend/backdrop.rs`). The panels dress
  themselves to the scene: dark glass with light text over a dark desktop,
  light glass with dark text over a bright one.
- **The bar**: BitUI's ghost, the focused application's name, Window; on the
  right Bluetooth, Wi-Fi, the battery (green with a bolt cut out of it while
  charging), the Control Centre button and the clock. Readings come straight
  from `/sys` — no upower, no NetworkManager — and a module the machine does
  not have is not drawn.
- **The Dock**: one tile per window, colour from the application id, running
  dots, the focused window's dot solid. Click raises; click the one in front
  to put it away; click a minimized one to bring it back.
- **Menus**: the ghost's, the application's and the window list. Shortcuts
  are read out of the keymap, so a menu never prints a key that does
  nothing. Open one without a pointer with
  `busctl --user call org.bitui.Compositor1 /org/bitui/Compositor1 \
   org.bitui.Compositor1 OpenMenu s window`.
- **Control Centre**: Wi-Fi, Bluetooth, Do Not Disturb and Appearance
  switches, Display and Sound sliders, the battery. Appearance and Do Not
  Disturb are BitUI's own and always work; the radios go through
  `/dev/rfkill`, brightness through `/sys/class/backlight` and sound through
  `wpctl`, and each says so in the log when the session lacks the privilege
  rather than pretending the switch moved.

Both strips come out of `window_zone`, so a window can no more be placed
under the menu bar than under a panel of its own — and a zoomed window's
notch docks *into* the bar, which costs it nothing.

`appearance.panels = false` turns both off; `appearance.panel_glass = false`
leaves them a plain translucent tint. `shell/` (the old Qt layer-shell bar)
is superseded by all of this and is no longer built into the session.

## What was wrong, and what was done about it

### 1. The notch was painted in the wallpaper's colour

The notch takes its colour from the window below it, read back out of the
rendered frame. The read used screen coordinates directly, but GL addresses a
window surface **from the bottom up**, so it sampled the mirrored point: for a
window near the top of the screen, the desktop near the bottom of it. The
notch came out dark grey and changed every time anything moved.

`backend::edge::patch_at` now takes a `FrameOrigin` and each backend says
which way up its framebuffer is — bottom-up for the nested window surface,
top-down for a framebuffer BitUI renders into itself on DRM. Tested both ways.

### 2. Every read-back dropped a frame

`map_texture` makes the GL context current *without* a drawing surface. The
`eglSwapBuffers` that followed therefore failed with `BAD_SURFACE`, the frame
was dropped and the surface recreated — three times a second, worst exactly
when the desktop was busiest, which is what made dragging a window feel
broken. The integration suite was reporting ~30 EGL errors a run.

The read now finishes before the frame is submitted (it has to: after a swap
the buffer no longer holds the frame that was read), and the window surface is
bound again before the swap. Back to one EGL message per run, the documented
first-frame one.

### 3. Moving a window left trails behind it

The controls overlay's old position was being appended to the damage handed
to `eglSwapBuffersWithDamage`, for regions that were never redrawn that frame
— which publishes stale back-buffer pixels rather than repairing anything.
Smithay's damage tracker already damages both the old and the new geometry of
an element that moved, and the last geometry of one that has gone, so the
whole mechanism (`moved_controls_rects`, `Controls::last_controls_rect`, and
its three call sites) is gone.

### 4. Applications still drew their own close buttons

Ghostty was the example. It is not nesting, and it is not `GTK_CSD`: **GTK 4
never implemented `xdg-decoration`**, so BitUI's "server-side, always" was
being said in a language those applications do not speak. They ask over KDE's
older `org_kde_kwin_server_decoration` instead — Ghostty's own documentation
for `window-decoration` says so.

BitUI now implements that protocol too, announces `Server` as the default and
answers every request with it. Checked by running Ghostty inside BitUI: no
title bar, no close button, the terminal's own content running to the top edge
with only BitUI's three controls over it. Qt applications use the same
protocol, so they are covered by the same change.

### 5. The DRM/KMS backend could only ever have shown a black screen

Rewritten (`compositor/src/backend/drm.rs`). What was wrong with it:

- **The frame interval was 60 seconds.** The refresh rate is in millihertz;
  it was being multiplied as if it were hertz.
- **`frame_submitted()` was never called**, so after two or three frames the
  swapchain had no buffers left and rendering stopped for good.
- **A second `wl_display` was created**, with its own event source. Clients
  connect to the one `main.rs` already owns, so nothing they sent was ever
  dispatched — the shell could not have appeared.
- **The swapchain was pinned to linear ARGB8888**, rather than the formats
  the EGL context says it can render into.
- **There was no input at all.** No libinput, so a TTY session would have
  been uncontrollable.
- **`BITUI_ALLOW_RENDER_NODE=1`** (in the old `run-tty.sh`) let it fall back
  to a render node, which cannot modeset: a guaranteed black screen.
- It took the DRM master lock on *every* card it opened while looking for a
  display, including ones it then did not use.
- The master lock ioctl numbers were wrong (`0x4000641c`/`0x1d`; the real
  ones are `DRM_IO(0x1e)`/`DRM_IO(0x1f)`), so the hand-rolled `libc::ioctl`
  calls could not have done what they claimed. The `drm` crate's own
  `acquire_master_lock` is used now, and the hand-rolled ioctls and the
  `libc`, `gbm`, `drm` and `drm-fourcc` direct dependencies are gone —
  Smithay re-exports all of them, so there is one version of each.

Now: picks the card with a connected display (before taking any lock),
`BITUI_DRM_CARD` and `BITUI_DRM_CONNECTOR` to override, the connector's
*preferred* mode with the refresh worked out from its own timings, scan-out
paced by the page flip with an idle timer behind it, libinput through udev,
and the master lock released on exit.

Relative pointer motion was also missing from `input::dispatch`: a mouse
reports how far it moved, not where it is, so on real hardware the pointer
would never have moved. Both kinds of device now go through one
`move_pointer`, and the pointer is clamped to the outputs.

---

## Not yet proven

**The DRM backend has not been run on a TTY.** It cannot be tested from
inside a graphical session — the display is already taken — and taking it over
from here would end the session. From inside GNOME it correctly picks
`card1` (the one with `eDP-1` connected) and stops with:

> cannot take the display from /dev/dri/card1: Permission denied. Something
> else is already driving it — run BitUI from a TTY, not from inside another
> desktop.

To try it: **Ctrl+Alt+F3**, log in, then

```bash
cd ~/devel/BitUI
sudo ./scripts/run-tty.sh          # compositor + shell + a terminal
```

Quit with **Super+Shift+E**; the log is `/run/user/0/bitui-tty.log`. Switching
VT away and back is *not* supported yet (no seat manager — M8), so quit first.
If the screen stays black, that log will say which card and connector were
chosen and at what mode.

---

## Everyday commands

```bash
cargo test --manifest-path compositor/Cargo.toml   # 271 unit tests
./scripts/stop-all.sh && ./scripts/integration-test.sh   # 55 assertions
./scripts/try-bitui.sh                             # click around, nested
./scripts/dev-shell.sh                             # ...with the Qt shell
./scripts/capture-frame.sh /tmp/f.png -- ghostty   # one real frame, as a PNG
```

## Environment

- GPU 0: Intel Raptor Lake (i915), `/dev/dri/card0` — nothing connected
- GPU 1: NVIDIA RTX 4080, `/dev/dri/card1` — `eDP-1`, the laptop panel
- No `libseat`/`seatd` installed, which is why the DRM path is root-only
