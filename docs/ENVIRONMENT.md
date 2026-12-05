# Development environment

Recorded by inspection on 2026-12-05. Regenerate with `scripts/check-env.sh`.

## Host

| | |
|---|---|
| OS | Arch Linux (rolling), kernel 7.3.6-arch1-2 |
| Architecture | x86_64 |
| CPU / RAM | 24 cores / 62 GiB |
| Session | Wayland (`wayland-1`), XWayland on `:1` |

**The development host is Linux, and is the same platform as the target.**
The project brief anticipated a macOS host needing containers, a VM, or
cross-compilation for Linux builds. None of that is necessary: the compositor
builds and runs natively here, and can be tested nested inside the existing
Wayland session. See ARCHITECTURE.md §0.

## Toolchain present

| Tool | Version |
|---|---|
| rustc / cargo | 1.100.1 (distro, no rustup) |
| gcc | 16.2.1 |
| clang | 23.1.5 |
| cmake | 4.5.1 |
| ninja | 1.13.2 |
| qmake6 / Qt | 6.12.1 |
| git | 2.56.1 |
| podman | 6.2.1 |
| systemd | 262 |

## Development libraries present

`wayland-server` 1.26 · `wayland-client` 1.26 · `wayland-protocols` 1.50 ·
`libinput` 1.32 · `libudev` 262 · `xkbcommon` 1.13.2 · `gbm` 26.3.1 ·
`libdrm` 2.4.134 · `EGL` 1.5 · `dbus-1` 1.16.4 · `pixman-1` 0.46.4 ·
`Qt6Core/Quick/Qml/Widgets/WaylandClient` 6.12.1 · `Xwayland`

## Known gaps

| Missing | Needed for | Action |
|---|---|---|
| `libseat` / `seatd` | Running the compositor on a bare TTY without root | Install before M1's DRM backend. Not needed for nested development. |
| `meson` | Building some Wayland-ecosystem deps from source | Install only if required. |
| `rustup` | Pinned toolchains, cross-targets | Distro Rust 1.100 is new enough. Add rustup at M9 for aarch64. |
| A Wayland test client | Manual verification | `foot` or `weston-terminal`; see `docs/BUILDING.md`. |

## Notes

- Rust is distro-managed, so `rust-toolchain.toml` pins an edition and a
  minimum version rather than an exact toolchain, to avoid fighting rustup's
  absence.
- Nested development runs the compositor inside the current session as an
  ordinary Wayland client. Crashes cost a window, not a session.
