# Building and running BitUI

## Requirements

Linux, Wayland, Rust 1.85+, and the development libraries listed in
[ENVIRONMENT.md](ENVIRONMENT.md). Check your machine first:

```sh
scripts/check-env.sh
```

On Arch:

```sh
sudo pacman -S --needed rust qt6-base qt6-declarative qt6-wayland \
    wayland wayland-protocols libinput libxkbcommon mesa libdrm \
    pixman dbus xorg-xwayland seatd cmake ninja pkgconf
```

`seatd` is only needed to run BitUI on a bare TTY (M1). Nested development does
not require it.

## Build

```sh
cargo build --release --manifest-path compositor/Cargo.toml
```

The release profile is LTO'd, single-codegen-unit and stripped, which keeps the
binary and its resident footprint small (ARCHITECTURE.md §11). Debug builds are
fine for development and much faster to produce.

## Run

### Nested (the normal development loop)

```sh
scripts/dev-run.sh               # compositor only
scripts/dev-run.sh konsole       # compositor with a client inside it
```

This runs BitUI as a window inside your current session. A crash costs a
window, not your session, and no VM is involved.

The compositor prints the Wayland socket it binds, for example
`listening on WAYLAND_DISPLAY=wayland-2`. To attach a client by hand:

```sh
WAYLAND_DISPLAY=wayland-2 QT_QPA_PLATFORM=wayland konsole --separate
```

Note that the compositor deliberately does **not** set `WAYLAND_DISPLAY` in its
own environment — the nested backend is itself a Wayland client of the host
session, and overwriting it makes the compositor connect to its own socket and
deadlock. Children get the variable set on their own process.

### On real hardware

From a TTY — **Ctrl+Alt+F3**, log in, then:

```sh
sudo ./scripts/run-tty.sh              # compositor, shell and a terminal
sudo ./scripts/run-tty.sh ghostty      # ...with exactly these applications
```

Quit with **Super+Shift+E**. The log is `/run/user/0/bitui-tty.log`, and it
names the card, the connector and the mode it chose — which is the first
thing to read if the screen stays black.

`sudo`, because modesetting needs DRM master and BitUI has no seat manager
yet. That arrives with the login manager (M8), and with it unprivileged
start-up and VT switching; until then, switching VT away from BitUI and back
is not supported, so quit first.

| Variable | Effect |
|---|---|
| `BITUI_BACKEND=drm` | Use the hardware backend. The default is `nested`. |
| `BITUI_DRM_CARD=1` | Use a particular GPU — `1`, `card1` or `/dev/dri/card1`. The default is the first card with a display connected to it. |
| `BITUI_DRM_CONNECTOR=eDP-1` | Use a particular display. The default is the first connected one. |
| `BITUI_CONFIG=/path/to.toml` | Use this configuration instead of the one in `~/.config/bitui/`. |
| `BITUI_DBUS_NAME=org.bitui.CompositorTest1` | Claim a different bus name, so a second compositor started beside a running one is reachable rather than silently talking to the first. |

It refuses to start from inside a graphical session, because the display is
already taken; use the nested backend there.

## Logging

`BITUI_LOG` takes a `tracing` filter. The default turns down Smithay's GL and
EGL modules, which otherwise log the full extension list on every start.

```sh
BITUI_LOG=debug scripts/dev-run.sh
BITUI_LOG=info,bitui_compositor=trace scripts/dev-run.sh
```

One `EGL_BAD_SURFACE` error on the first frame is expected: the buffer age of a
surface that has never been swapped is undefined, and BitUI treats the error as
"assume full damage", which is correct for a first frame.

## Memory

```sh
scripts/measure-memory.sh        # against the budget
scripts/measure-memory.sh -v     # plus the largest mappings
```

It exits non-zero if any component is over its own-memory ceiling, so it can
gate a build. Read ARCHITECTURE.md §11 before interpreting the numbers: the
budgeted figure is OWN memory, not the total, because the GPU driver dominates
any total and is not BitUI's to control.

## Tests

```sh
cargo test                              # unit tests, every crate
cargo clippy --all-targets -- -D warnings
./scripts/integration-test.sh           # starts a real compositor, drives it
```

`scripts/integration-test.sh` needs a running Wayland or X11 session, because
the compositor currently only has a nested backend; it skips cleanly with exit
status 0 when there is no display. It ends by running
`scripts/measure-memory.sh` and fails if anything is over its budget.

### Looking at what BitUI draws

Two ways, both of which render with the real painting code rather than a mockup.

**A frame from the running compositor.** The compositor can read its own
framebuffer back:

```sh
./scripts/capture-frame.sh /tmp/frame.png -- ./target/release/bitui-probe toplevel hold=20000
```

It starts a compositor with `BITUI_CAPTURE=<file>,<frame>`, runs the client,
waits for the frame and converts it to PNG. This is a developer tool, not the
screenshot feature — that is M7.

**Surfaces, without starting anything.** Setting `BITUI_REFERENCE_IMAGES` while
running the tests drops each painted surface there as a PPM:

`BITUI_REFERENCE_CURSOR_HEIGHT=<pixels>` renders the pointers at a size other
than the configured one. A pointer is nineteen pixels tall, which is too small
to judge a shape by; rendering the same drawings at 120 shows whether an
outline crosses itself or a corner is being clipped.

```sh
BITUI_REFERENCE_IMAGES=/tmp/bitui-ref cargo test
```

Useful when working on the look of the window controls or a dialog, since it
skips the compositor entirely.

## Building on a non-Linux host

BitUI targets Linux and the development machine is Linux, so this is not the
supported path — but if you are on macOS or Windows, build in a Linux
container:

```sh
podman run --rm -it -v "$PWD:/src:Z" -w /src archlinux:latest \
  bash -c 'pacman -Sy --noconfirm rust wayland libinput libxkbcommon mesa \
           libdrm pixman dbus pkgconf && \
           cargo build --release --manifest-path compositor/Cargo.toml'
```

A container can build BitUI but cannot usefully run it: the compositor needs a
seat, a GPU and a display. Running it needs a Linux machine or a VM with GPU
passthrough.
