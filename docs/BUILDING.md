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

Not yet. The DRM/KMS backend lands in M1; see [../ROADMAP.md](../ROADMAP.md).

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
cargo test --manifest-path compositor/Cargo.toml
cargo clippy --manifest-path compositor/Cargo.toml -- -D warnings
```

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
