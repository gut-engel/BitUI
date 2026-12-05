# BitUI

An independent, open-source desktop environment for Linux.

BitUI recreates the desktop experience, interaction patterns and visual design
philosophy of classic Aqua-era desktops — as an original implementation, on
Wayland. It is a desktop environment: a compositor, a shell and a set of system
applications. Not a theme, not a skin, not a pile of extensions.

**Status: early. Milestone M0 of 9 is complete** — project foundations and a
minimal Wayland compositor that hosts real clients. The global menu bar, the
four window controls, the Dock and search are designed but not yet built. See
[ROADMAP.md](ROADMAP.md) for exactly what works and what does not.

Nothing in this repository is a mockup. Features that are not implemented are
absent, not faked.

## What makes BitUI BitUI

- **A genuinely global menu bar.** One menu bar, top-left of the screen, no
  opaque panel behind it. The focused application's menus appear there; no
  application draws its own menu bar.
- **Four window controls**, always in this order:
  **RED** force-kill · **GREY** close · **YELLOW** minimize · **GREEN** zoom.
  Red terminates the application's whole process scope so nothing survives in
  the background; grey is an ordinary close.
- **Light.** BitUI's own idle memory cost is budgeted and measured, not hoped
  for. See [ARCHITECTURE.md](ARCHITECTURE.md) §11.
- **Original throughout.** No Apple code, assets, artwork or trademarks.

## Documentation

| | |
|---|---|
| [ARCHITECTURE.md](ARCHITECTURE.md) | Components, technology choices and the reasoning behind them |
| [ROADMAP.md](ROADMAP.md) | Milestones, with honest status |
| [docs/BUILDING.md](docs/BUILDING.md) | How to build and run it |
| [docs/ENVIRONMENT.md](docs/ENVIRONMENT.md) | The development environment, as inspected |

## Quick start

```sh
scripts/check-env.sh                  # what is present, what is missing
scripts/dev-run.sh konsole            # BitUI nested in your current session
scripts/measure-memory.sh             # memory against the budget
```

`dev-run.sh` runs the compositor as a window inside your existing Wayland
session, so a crash costs a window rather than your session.

## Target platform

Linux and Wayland. BitUI uses no macOS APIs and makes no host-specific path a
runtime dependency; it must install and run on a clean Linux machine.

## Licence

GPL-3.0-or-later.
