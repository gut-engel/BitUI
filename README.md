# BitUI

An independent, open-source desktop environment for Linux.

BitUI recreates the desktop experience, interaction patterns and visual design
philosophy of modern macOS — as an original implementation, on
Wayland. It is a desktop environment: a compositor, a shell and a set of system
applications. Not a theme, not a skin, not a pile of extensions.

**Status: usable, unfinished.** The compositor hosts real clients and draws
the menu bar, the Dock, the Control Centre and the window controls itself.
It ships four programs: the compositor, Settings, a terminal and a login
screen. What is not built is listed plainly in
[ROADMAP.md](ROADMAP.md) — the global application menu (File, Edit…) is the
large one.

Nothing in this repository is a mockup. Features that are not implemented are
absent, not faked.

## What makes BitUI BitUI

- **A genuinely global menu bar.** One menu bar, top-left of the screen, no
  opaque panel behind it. The focused application's menus appear there; no
  application draws its own menu bar.
- **Three window controls**, always in this order:
  **RED** close · **YELLOW** minimize · **GREEN** zoom.
  Red is an ordinary close — and *held down*, it force-quits: it terminates the
  application's whole process scope, so nothing survives in the background.
  The button fills as you hold it, which is a confirmation you cannot dismiss
  by reflex.
- **Light.** BitUI's own idle memory cost is budgeted and measured, not hoped
  for. See [ARCHITECTURE.md](ARCHITECTURE.md) §11.
- **Original throughout.** No Apple code, assets, artwork or trademarks.

## Installing

One command, on a fresh Arch install:

```sh
curl -fsSL https://raw.githubusercontent.com/gut-engel/BitUI/main/scripts/bootstrap.sh | bash
```

That installs the packages BitUI needs, builds it, and installs it. Add
`--greeter --start` to set up BitUI's own login screen, enable it and
start it:

```sh
curl -fsSL https://raw.githubusercontent.com/gut-engel/BitUI/main/scripts/bootstrap.sh | bash -s -- --greeter --start
```

**`--start` ends your current graphical session**, because starting the
login manager is what that means. It asks first, and tells you the two
commands that undo it. Add `--dry-run` to any of this to see every
command it would run without running one of them — piping a script from
the internet into a shell deserves that much.

Or with `makepkg`, which is the same build as a package:

```sh
git clone https://github.com/gut-engel/BitUI
cd BitUI/packaging/arch && makepkg -si
```

Then log out and pick **BitUI** from your login screen's session list.
A cold build takes a few minutes — it is a lot of Rust.

Or without a package:


```sh
scripts/install.sh              # build, test, install into /usr/local
scripts/install.sh --greeter    # and use BitUI's own login screen
scripts/install.sh --uninstall  # put everything back
```

It checks what BitUI links against before building anything, and tells
you the `pacman` line to fix it; it refuses to install if the tests do not
pass, because a desktop that fails its own tests is one you may not be
able to log out of. `--skip-tests` overrides that, and `--prefix ~/.local`
installs without touching anything root owns.

### What it needs

`wayland libinput libxkbcommon mesa libglvnd systemd-libs libdrm`, plus
`cargo` to build. Optional: `seatd` to run from a TTY rather than nested
inside another Wayland session, `greetd` for the login screen, and any
Nerd Font if your shell prompt uses icon glyphs.

`--greeter` is separate and opt-in. BitUI's login screen is a
[greetd](https://sr.ht/~kennylevinsen/greetd/) greeter: greetd owns the PAM
conversation and starts the session, and BitUI only draws the screen and
relays what is typed. Nothing in BitUI runs as root or checks a password —
authentication is the one part of a desktop where a mistake is not a bug
but a way into the machine, so it is left to a small daemon built for it.
The flag backs up your existing greetd config and tells you how to undo
everything before it changes anything.


## The desktop picture

Point BitUI at an image and it uses it for the desktop, the login
screen and the lock screen:

```toml
[appearance]
wallpaper = "/home/you/Pictures/ridge.jpg"
```

PNG, JPEG, GIF, WebP, BMP and TIFF. It is cropped to fill the screen,
never stretched and never letterboxed, and each monitor takes the piece
of it that suits its own shape rather than getting a squashed copy.

The login screen runs as the `greeter` user and cannot read your home
directory — that is the point of greetd's design — so for a picture
there, put the same key in `/etc/bitui/config.toml`.

A photograph is not free. The gradient desktop BitUI draws by default
costs sixteen kilobytes; a photograph costs its own pixels, which is
about four megabytes at 1080p. BitUI decodes it no larger than the
biggest screen you have, paints it once, and then releases the decoded
copy — measured, that is 22 MB against the 25 MB budget rather than 32.

That measurement is on a 1280x800 screen. On a 4K monitor the picture
is held at four times the pixels and will very likely go over the
budget; it is a known limitation rather than a solved problem
(ARCHITECTURE.md §11).

## Locking the screen

`Super+L`, or **Lock Screen** in the menu, or over D-Bus:

```sh
busctl --user call org.bitui.Compositor1 /org/bitui/Compositor1 \
  org.bitui.Compositor1 Lock
```

While the screen is locked the compositor composites **nothing** of the
session — not the windows, not the menu bar, not the Dock. The frame is
the pointer, the lock, and the desktop picture. A client's pixels never
reach the framebuffer at all, so there is no frame for a stacking
mistake or a damage-tracking bug to leak.

Unlocking asks PAM, through `/etc/pam.d/bitui`, which the installer
writes and which defers to your system's own policy. BitUI runs
unprivileged: `pam_unix` does the check through the setuid
`unix_chkpwd`, and nothing here reads `/etc/shadow` or runs as root.

**If there is no PAM service, BitUI refuses to lock at all.** A lock
screen that cannot authenticate is a reboot with extra steps, so it
declines and says so rather than putting up a screen it cannot dismiss.

One consequence worth knowing: wrong passwords at the lock screen go
through the same `pam_faillock` as wrong passwords at login. On most
distributions three wrong guesses lock the account for ten minutes —
including locking you out of your own lock screen. `faillock --user
you --reset`, as root, clears it. Every lock screen on Linux behaves
this way; it is not BitUI being clever.

## What it ships

| | |
|---|---|
| `bitui-compositor` | The compositor, and the shell it draws: menu bar, Dock, Control Centre, window controls |
| `bitui-settings` | Settings, as an ordinary Wayland client |
| `bitui-terminal` | A terminal with its own VT engine, tabs, 256-colour and truecolour |
| `bitui-greeter` | The login screen |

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
