# BitUI — Architecture

BitUI is an independent, open-source Linux desktop environment. It recreates the
desktop experience, interaction patterns and visual design philosophy of classic
Aqua-era desktops, as an original implementation, on Wayland.

It is a desktop environment: a compositor, a shell, and a set of system
applications. It is not a theme, a skin, or a collection of extensions for
someone else's desktop.

**Non-goals:** BitUI uses no Apple source code, proprietary assets, artwork,
fonts or trademarks. All icons, wallpapers and branding are original. "Aqua-inspired"
describes a visual philosophy — glossy depth, pinstripes, soft shadows, restraint —
reimplemented from scratch.

---

## 0. Target and development platform

| | |
|---|---|
| **Target OS** | Linux (x86_64 first, aarch64 later) |
| **Display protocol** | Wayland, with XWayland for legacy clients |
| **Development host** | Linux (Arch), native |

The original project brief assumed development on a macOS host with Linux
containers or a VM for builds. **The actual development machine is Arch Linux
x86_64** (see `docs/ENVIRONMENT.md`). This removes the need for
cross-compilation, a build VM, or any macOS-host tooling, and it lets us run and
test the real compositor on the real target platform from the first commit.

The constraint the brief was protecting still holds and is enforced:
**no macOS API is used, and no host-specific path is a runtime dependency.**
BitUI must install and run on a clean Linux machine. If development ever moves to
a macOS host, the Linux container workflow in `docs/BUILDING.md` is the
fallback — but it is not the primary path and is not required today.

---

## 1. Component map

```
┌──────────────────────────────────────────────────────────────────┐
│  bitui-compositor            Rust + Smithay                      │
│  ───────────────────────────────────────────────────────────────  │
│  • Wayland server, output/input/seat management                   │
│  • Window management, workspaces, focus                           │
│  • Server-side decorations: the four window controls              │
│  • Process-scope tracking (for RED force-kill)                    │
│  • XWayland hosting                                               │
│  • Privileged protocols for the shell (layer-shell, foreign-toplevel)│
└───────────────┬──────────────────────────────────────────────────┘
                │ Wayland (layer-shell, foreign-toplevel) + D-Bus
┌───────────────┴──────────────────────────────────────────────────┐
│  bitui-shell                 Qt 6 / QML                           │
│  ───────────────────────────────────────────────────────────────  │
│  • Global menu bar (top layer, exclusive zone)                    │
│  • Dock (bottom layer)                                            │
│  • Spotlight-style search (overlay layer)                         │
│  • Notification Center, Control Center                            │
└───────────────┬──────────────────────────────────────────────────┘
                │ D-Bus
┌───────────────┴──────────────────────────────────────────────────┐
│  System applications        Qt 6 / QML, separate processes        │
│  bitui-files · bitui-settings · bitui-terminal                    │
└──────────────────────────────────────────────────────────────────┘
```

Every box is a separate process. The shell crashing must not take down the
compositor, and vice versa the shell must be restartable without ending the
session.

---

## 2. Technology choices, and why

| Layer | Choice | Rationale |
|---|---|---|
| Compositor | **Rust + Smithay 0.7** | Memory safety in the one process whose crash ends the session. Smithay is a library, not a framework, so we own the window-management policy — which is the whole point of BitUI. |
| Shell UI | **Qt 6.12 / QML** | GPU-accelerated scene graph, declarative animation (needed for Dock magnification and Aqua motion), mature Wayland client support, `QtWaylandClient` gives us layer-shell access. |
| IPC | **D-Bus** | Already the Linux standard. Session bus for shell↔compositor↔apps. |
| Global menu transport | **`com.canonical.AppMenu.Registrar` + `com.canonical.dbusmenu`** | *Existing* infrastructure, already supported by Qt, GTK (via exporter) and Electron. Reinventing it would mean no application ever supports BitUI's menu bar. |
| Window list | **`ext-foreign-toplevel-list-v1`** + BitUI D-Bus for actions | The standardised list protocol, so third-party tools can enumerate BitUI's windows. It is read-only by design, so activate/close/minimize travel over BitUI's own D-Bus instead. See below. |
| Window decoration | **`xdg-decoration-v1`, server-side mode** | The four controls are a BitUI identity feature. They must look and behave identically everywhere, which means the compositor draws them, not the client. |
| Process tracking | **systemd transient scopes** | Reuses cgroup accounting rather than hand-rolling process trees. |
| Legacy apps | **XWayland** | Rootless, on demand. |

### Dependencies evaluated and deliberately *not* taken

- **`wlr-foreign-toplevel-management-v1`** — the obvious choice for the Dock,
  and what this document originally specified. Dropped once implementation
  began: Smithay 0.7 does not provide it, and it has been superseded by the
  `ext-` protocol family. BitUI instead implements the standardised
  `ext-foreign-toplevel-list-v1` (which third-party status bars and window
  switchers can use) and carries the *actions* the Dock needs — activate,
  close, minimize, and which window is focused — over its own D-Bus interface.
  D-Bus was already the architecture's IPC choice and the Dock is a
  first-party component, so this costs nothing the Dock cares about while
  avoiding a from-scratch implementation of a deprecated protocol.
- **wlroots** — a strong compositor library, but C, and its layout policy is
  more opinionated than we want. Smithay gives finer control over decoration
  and focus policy. (Reconsider only if Smithay's DRM backend proves unstable.)
- **KWin / Mutter as a base** — would make BitUI a theme-plus-plugins on
  someone else's desktop, which the brief explicitly rules out.
- **GTK for the shell** — weaker declarative animation story than QML.
- **A custom menu protocol** — rejected; see dbusmenu above.
- **Writing our own notification daemon spec** — we implement
  `org.freedesktop.Notifications` instead.

We implement freedesktop standards wherever one exists: `.desktop` entries,
XDG base directories, XDG portals, `org.freedesktop.Notifications`,
`org.freedesktop.ScreenSaver`, MPRIS, StatusNotifierItem, PolicyKit.

---

## 3. The global menu bar

This is a defining feature, and the hardest thing in BitUI, because on Linux
the menu bar is not where applications expect to put their menus.

### Transport

An application exports its menu structure over D-Bus as a `dbusmenu` object and
registers the (window, object path) pair with a **registrar** service at
`com.canonical.AppMenu.Registrar`. BitUI's shell *is* that registrar. When
window focus changes, the shell looks up the focused window's menu object and
renders it. The application never draws a menu bar at all.

```
app ──exports dbusmenu──┐
                        ├──> bitui-shell (registrar) ──renders──> top-left of screen
compositor ──focus────> ┘
```

Focus tracking uses the compositor's own D-Bus signal, so the shell knows which
toplevel is active and which PID owns it. See *Window list and window actions*
below for why this is not `wlr-foreign-toplevel-management-v1`.

### Per-toolkit support

| Toolkit | Mechanism | Status |
|---|---|---|
| Qt 5/6 | `appmenu-qt` platformtheme / `QDBusMenuBar` (built in) | native |
| GTK 3/4 | `GMenuModel` exported on the window; shell bridges GMenu→dbusmenu | bridge needed |
| Electron / Chromium | exports dbusmenu when a registrar is present | native |
| XWayland legacy | `_KDE_NET_WM_APPMENU_*` window properties | native |
| Everything else | **fallback, below** | — |

### Fallback for applications with no exported menu

Never show an empty menu bar. In order of preference:

1. **Synthesised menu.** The shell builds a minimal, *real* menu from what it
   knows: the app identity (name, icon, Quit, About, Preferences if the
   `.desktop` file declares an action), plus Window and Help. These items work —
   Quit goes through the compositor's process-scope tracking.
2. **In-window menu passthrough.** If the app insists on drawing its own menu
   bar, it does; the global bar then shows only the app identity menu plus
   Window and Help. No duplicated, non-functional entries.

The arrangement is fixed: **app icon + name**, then File, Edit, View, Go,
Window, Help. Menus the application does not provide are not shown rather than
shown greyed-out and dead.

### Visual requirements (hard constraints)

- No opaque full-width panel. No separate toolbar background.
- Transparent by default; optional *subtle* translucency.
- Menus sit flush in the top-left corner of the screen.
- Compact spacing, elegant typography.
- The bar still reserves an exclusive zone so windows do not slide under it.

---

## 4. The four window controls

Order, left to right, always: **RED → GREY → YELLOW → GREEN**.

| | Control | Behaviour |
|---|---|---|
| 🔴 | **Force kill** | Terminates the application's entire process scope. `SIGTERM` to the scope, then `SIGKILL` after a timeout. Optional confirmation dialog (default: on). |
| ⚪ | **Close** | Ordinary `xdg_toplevel.close`. The application decides what happens; its lifecycle is untouched. |
| 🟡 | **Minimize** | Minimizes; the window becomes reachable from the Dock. |
| 🟢 | **Zoom** | Toggles maximize / restore. |

### Force-kill, safely

The dangerous part is killing the *right* processes and no others. We do not
walk `/proc` guessing at parent-child relationships.

1. Every application the Dock or search launches is started in a **systemd
   transient scope** (`app-bitui-<id>-<pid>.scope`). The scope is the process
   boundary.
2. The compositor reads the client's PID from its Wayland socket credentials
   (`SO_PEERCRED`) and resolves it to its cgroup by reading
   `/proc/<pid>/cgroup`.
3. Force-kill sends `SIGTERM` to every process in that cgroup, waits
   (default 2s), then `SIGKILL` to whatever remains.
4. For a client we did not launch and that has no BitUI scope, we fall back to
   the process group, and *never* beyond it. If the scope cannot be determined
   with confidence, the confirmation dialog says so plainly instead of
   guessing.

This is what "prevents the application from continuing to run in the
background" means concretely: the cgroup is emptied, so helper processes,
renderers and daemons spawned by the app go with it.

Decorations are drawn by the compositor (`xdg-decoration-v1`, server-side
preferred). Clients that refuse server-side decorations keep their own, and the
compositor does not double-decorate them.

---

## 5. Search (Spotlight-inspired)

A shell overlay on the Wayland overlay layer, opened by **Super + Space**.
Centered, keyboard-driven, dismissed on Escape or focus loss.

Architecture: a thin UI over a **provider** interface. Each provider is async
and independently cancellable; results are ranked by a shared fuzzy matcher
plus a frecency score. Slow providers never block fast ones — applications
appear instantly while file results stream in.

Built-in providers: applications (`.desktop` index, watched for changes),
recent applications, files and directories, settings panes, calculator,
unit conversion.

Providers are plugins (D-Bus service + a small manifest), so third parties add
search sources without touching the shell.

Hard requirement: **the first keystroke must show results.** The `.desktop`
index is built at shell start and kept warm in memory; file search delegates to
an existing index where one is present rather than walking the filesystem
synchronously.

---

## 6. Dock

Bottom of the screen by default (configurable to left or right). A layer-shell
surface with an exclusive zone.

Pinned applications, running-application indicators, minimized windows,
separator, trash. Smooth hover animation, optional magnification. Click to
launch or raise; right-click for a context menu driven by the `.desktop` file's
declared actions. Launches go through the same transient-scope mechanism that
makes force-kill reliable.

---

## 7. Configuration

- Format: **TOML**, at `$XDG_CONFIG_HOME/bitui/`.
- `compositor.toml`, `shell.toml`, `keybindings.toml`.
- Live-reloaded on change; no session restart to retheme.
- Defaults are compiled in, so a missing or corrupt config never breaks login.
- Liquid Glass **off** by default. Classic Aqua is the default appearance.

---

## 8. Session startup

```
display manager → /usr/share/wayland-sessions/bitui.desktop
                → bitui-session (script)
                   ├─ exports XDG_CURRENT_DESKTOP=BitUI
                   ├─ starts bitui-compositor
                   └─ compositor starts, then launches:
                        bitui-shell          (menu bar, dock, search)
                        xdg-desktop-portal-bitui
                        bitui-notificationd
```

The shell is supervised: if it dies, the compositor restarts it. Losing the
menu bar must not mean losing the session.

---

## 9. Repository layout

```
compositor/      Rust — bitui-compositor
shell/           Qt 6 / QML — bitui-shell
  src/             C++ backend
  qml/             UI
protocols/       Wayland protocol XML (third-party + BitUI's own)
assets/          Original icons, wallpapers, cursors
packaging/       wayland-sessions entry, systemd units, distro packaging
scripts/         Development helpers
docs/            Documentation
```

Rust and Qt sides build independently. There is no top-level build that
requires both, so the compositor can be developed and tested without a Qt
toolchain present and vice versa.

---

## 10. Testing strategy

Three layers, because a desktop environment is hard to test and "it looked
fine" is not a test:

1. **Unit** — `cargo test` for compositor logic; QTest for shell C++.
   Window-management policy, the fuzzy matcher, and process-scope resolution
   are pure logic and tested as such.
2. **Headless integration** — the compositor runs on its headless backend in
   CI with no GPU and no seat. Synthetic clients connect, map surfaces, and
   assert on geometry, focus order and decoration hit-testing.
3. **Nested interactive** — the compositor runs as a window inside the
   developer's existing Wayland session (`scripts/dev-run.sh`). This is the
   normal development loop: full compositor, real clients, no logout, no VM.

### The probe, and why assertions must be about observed behaviour

`bitui-probe` (`tools/probe`) is a real Wayland client that connects to a
running BitUI, asks for real surfaces, and prints what the compositor told it.
`scripts/integration-test.sh` drives it and asserts on that output.

This exists because "it started and nothing crashed" is not evidence. During
M1 the compositor was missing a call to Smithay's `on_commit_buffer_handler`,
so no surface's buffer size was ever recorded: every window had a zero-sized
bounding box, placement never ran, and the renderer had nothing to import.
Clients still received frame callbacks, because those were being sent
unconditionally — so a naive "did it get a frame?" check passed while nothing
was being drawn at all. The tests now assert on the configured size and on the
window actually reaching the toplevel list, which is what caught it.

**Always run the compositor through `scripts/with-compositor.sh`.** It puts the
compositor in its own process group and kills the group on exit, so a nested
compositor window is never left behind in the developer's live session.
`scripts/stop-all.sh` cleans up after a session that went wrong.

A milestone is not complete until it builds clean and has been run.
Static mockups are never presented as working features.

---

## 11. Memory budget

Low memory use is a **requirement**, not a later optimisation. A desktop
environment that idles at a gigabyte has spent the user's RAM on itself instead
of on their applications. BitUI's point is to be polished *and* light.

### The budget

A single RSS number is misleading for a compositor, because most of what it
maps is the GPU driver. So BitUI budgets three figures separately:

* **OWN** — anonymous memory, heap, stack and the BitUI binary itself. This is
  what BitUI's own code costs and the only part BitUI fully controls. **This is
  what the budget applies to.**
* **GPU** — the graphics driver stack (NVIDIA, Mesa, gallium, LLVM, DRM nodes).
  Hardware-dependent, shared with every other GL process on the system, and
  largely file-backed clean pages the kernel can evict under pressure. BitUI
  influences it only through which devices and drivers it initialises.
* **TOTAL** — PSS, the figure comparable to "GNOME idles at 800 MB".

| Component | OWN target | OWN ceiling |
|---|---|---|
| `bitui-compositor` | 15 MB | 25 MB |
| `bitui-shell` (menu bar + dock + search, one process) | 45 MB | 60 MB |
| `bitui-notificationd` | 5 MB | 8 MB |
| **Full idle session, OWN** | **≤ 65 MB** | **100 MB** |

All figures are PSS (proportional set size): private pages plus a fair share of
shared ones. RSS double-counts shared libraries and VSZ is meaningless for a
process that maps a GPU.

#### Measured, M0

`bitui-compositor` running nested with one mapped client, on the development
machine (RTX 4070 SUPER + Radeon WX 3200, NVIDIA 620.85 + Mesa 26.3):

| | OWN | GPU | LIBS | TOTAL |
|---|---|---|---|---|
| `bitui-compositor` | **13 MB** | 164 MB | 1 MB | 178 MB |

Inside the 25 MB own-memory ceiling. The 164 MB GPU figure is the driver, not
BitUI: `libLLVM` alone is 67 MB and `libgallium` 13 MB, loaded because this is
a dual-GPU machine and the EGL loader brings up Mesa for the second card
alongside NVIDIA's stack. Pinning the compositor to one render node should
remove roughly 80 MB of that; it is tracked in M1 with device selection, where
it belongs. On a single-GPU machine this figure is substantially lower.

The honest summary: **BitUI's own cost is 13 MB. The graphics driver costs
more than the desktop does.** That is worth stating plainly, because comparing
a bare `TOTAL` against another desktop's `TOTAL` on different hardware
compares drivers, not desktops.

### Decisions that follow from it

These are architectural, because memory is lost to architecture, not to
sloppy loops:

1. **One shell process.** The menu bar, Dock, search overlay, Notification
   Center and Control Center all live in `bitui-shell`. A Qt 6 process costs
   roughly 40–60 MB before it draws anything; splitting the shell into five
   processes would pay that five times. Separate processes are used only where
   isolation genuinely matters (compositor, applications).
2. **No QtWebEngine, ever, anywhere in the shell.** It would roughly triple the
   whole session's footprint on its own. No Electron in any first-party
   component.
3. **Every cache is bounded.** Icon cache is a fixed-capacity LRU holding
   rasterisations at the sizes actually displayed — never a full SVG rasterised
   at every size, never unbounded growth over a long session.
4. **The `.desktop` index stores parsed fields, not file contents**, with
   interned strings for repeated values (categories, exec prefixes). A few
   thousand entries must cost single-digit megabytes.
5. **Lazy construction, eager release.** The search overlay, Mission Control
   and Control Center QML components are instantiated on first use. On dismiss,
   their scene-graph resources and GPU textures are released; only the parsed
   component stays cached.
6. **Damage-tracked rendering.** The compositor redraws only changed regions
   and keeps no full-screen scratch copies per frame. This is a memory
   decision as much as a performance one.
7. **No per-window screenshot cache.** Mission Control and Alt+Tab previews
   render live surfaces; thumbnails are generated on demand at thumbnail size
   and dropped on close, rather than kept warm for every window.
8. **`MALLOC_ARENA_MAX=2` in the session environment.** glibc otherwise
   creates up to 8 arenas per core, which on a 24-core machine inflates RSS
   substantially in multithreaded Qt processes for no benefit here.
9. **Release builds are size- and LTO-tuned** (`lto = "fat"`,
   `codegen-units = 1`, `panic = "abort"`, symbols stripped).

### Enforcement

`scripts/measure-memory.sh` reports the OWN/GPU/LIBS split and a session total
for every running BitUI process, and exits non-zero when anything is over its
own-memory ceiling, so it works as a check and not just a report.
`scripts/measure-memory.sh -v` adds the largest individual mappings, which is
how the LLVM finding above was tracked down.
**Every milestone's exit criteria include being inside budget.** A milestone
that lands a feature and blows the budget is not done. Regressions are treated
as bugs, with the number recorded in the milestone notes — not as "we'll
profile it later".
