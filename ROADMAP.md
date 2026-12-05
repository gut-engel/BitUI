# BitUI — Roadmap

Sequential milestones. Each one builds, runs, and is tested before the next
begins. No milestone is marked done on the strength of a mockup.

Status: ✅ done · 🔨 in progress · ⬜ not started

---

## M0 — Foundation ✅

- ✅ Inspect development environment (`docs/ENVIRONMENT.md`)
- ✅ Project structure, git repository
- ✅ `ARCHITECTURE.md`, `ROADMAP.md`
- ✅ Build and run scripts, nested development loop
- ✅ Minimal Wayland compositor: starts, advertises a socket, accepts clients,
  maps and renders real client surfaces, routes keyboard and pointer input

**Exit criterion (met):** a real Wayland client (`foot`, `weston-terminal`)
connects to `bitui-compositor` and is visible and interactive, with the
compositor inside its memory budget (ARCHITECTURE.md §11).

Verified: a Qt 6 client (`konsole`) connects over `xdg-shell`, the compositor
logs `toplevel mapped windows=1`, the render loop runs at a steady ~3% CPU
with damage tracking, and the compositor measures **13 MB own memory** against
a 25 MB ceiling. `cargo clippy -- -D warnings` is clean.

M0 ships **no unit tests**, and that is deliberate rather than overlooked:
nothing in it is pure logic yet — every code path needs a live Wayland display
and a GPU, so a test would be an integration test without a harness to run it.
The harness is an M1 deliverable (headless backend), and the first real tests
land with the window-management policy and the fuzzy matcher, which are
testable in isolation. No placeholder tests were written to make a count look
better.

---

## M1 — Compositor core 🔨

The window management substrate everything else sits on.

- ✅ `xdg-shell`: toplevels, popups, correct configure/ack sequencing
- ✅ Floating window layout with sane initial placement (tested cascade policy)
- ✅ Focus policy: click-to-focus, focus-follows-new-window, Alt+Tab ordering
- ✅ Interactive move and resize, edge and corner grabs (tested arithmetic)
- ✅ Keyboard: xkb layouts, repeat, modifier state, configurable bindings
- ✅ `wlr-layer-shell-v1` with working exclusive zones ← *shell depends on this*
- ✅ `xdg-decoration-v1` negotiation (server-side preferred)
- ✅ `ext-foreign-toplevel-list-v1` ← *the window list the Dock reads*
- ✅ Clipboard and primary selection
- ✅ Zoom, minimize and close window operations
- ✅ Integration test harness (`bitui-probe` + `scripts/integration-test.sh`)
- ⬜ Multi-output: hotplug, per-output scale, cursor crossing boundaries
- ⬜ Pointer: cursor themes, surface-local coordinates
- ⬜ Touchpad gestures (scroll, pinch, swipe)
- ⬜ D-Bus window-management interface (activate/close/minimize + focus signal)
- ⬜ DRM/KMS backend, so BitUI runs on real hardware, not only nested
- ⬜ GPU device selection — pin the compositor to one render node rather than
  letting the EGL loader initialise every vendor's stack. Measured on the
  development machine (dual GPU): Mesa's `libLLVM` + `libgallium` add ~80 MB
  of driver mappings alongside NVIDIA's EGL stack. See ARCHITECTURE.md §11.
- ⬜ XWayland, rootless
- ⬜ Headless backend, so the integration tests run in CI without a GPU

**Exit criterion:** usable as a plain floating window manager on bare metal.
Open, move, resize, focus and close real applications, including X11 ones.

---

## M2 — Window controls ⬜

- ⬜ Compositor-drawn titlebar, server-side decoration mode
- ⬜ Four controls, RED → GREY → YELLOW → GREEN, with hover and press states
- ⬜ GREY: normal close request
- ⬜ YELLOW: minimize, with Dock handoff reserved
- ⬜ GREEN: zoom / restore, remembering the pre-zoom geometry
- ⬜ Transient-scope launcher (`systemd-run --scope`) and PID→cgroup resolution
- ⬜ RED: force-kill the scope — SIGTERM, timeout, SIGKILL
- ⬜ Confirmation dialog, on by default, configurable
- ⬜ Tests: hit-testing, zoom geometry round-trip, scope resolution,
  and the fallback path when no scope exists

**Exit criterion:** all four controls do exactly what §4 of ARCHITECTURE.md
says, verified against a multi-process application (a browser) where RED
leaves no surviving renderer processes.

---

## M3 — Global menu bar ⬜

The defining feature. Earns its own milestone.

- ⬜ `bitui-shell` skeleton: Qt 6 app, layer-shell surface on the top layer
- ⬜ `com.canonical.AppMenu.Registrar` implementation
- ⬜ `com.canonical.dbusmenu` consumer: structure, properties, activation,
  live updates, icons, accelerators, checkmarks, submenus
- ⬜ Focus tracking → menus swap when the active application changes
- ⬜ Fixed arrangement: app icon + name, File, Edit, View, Go, Window, Help
- ⬜ Transparent, no panel background, compact, exclusive zone reserved
- ⬜ Keyboard navigation and accelerator handling
- ⬜ Fallback: synthesised identity menu for apps that export nothing
- ⬜ GMenu → dbusmenu bridge for GTK applications
- ⬜ Right side: clock, system indicators, StatusNotifierItem host

**Exit criterion:** focus a Qt app, a GTK app and an Electron app in turn; each
one's real menus appear in the top-left and activating an item works. An app
with no exported menu shows a working identity menu, never a dead bar.

---

## M4 — Dock ⬜

- ⬜ Layer-shell surface, bottom layer, exclusive zone
- ⬜ `.desktop` index, icon theme lookup
- ⬜ Pinned items, persisted
- ⬜ Running indicators, grouping by application
- ⬜ Launch, raise, cycle windows of one application
- ⬜ Minimized-window entries, with the YELLOW handoff from M2
- ⬜ Hover animation, optional magnification
- ⬜ Context menus from `.desktop` actions, plus Quit and Force Quit
- ⬜ Drag to reorder, drag to pin, drop files onto an application
- ⬜ Configurable position, size, autohide
- ⬜ Trash

**Exit criterion:** the Dock is the primary way to launch and switch
applications for a day's real use.

---

## M5 — Search ⬜

- ⬜ Overlay surface, Super + Space, centered, Escape to dismiss
- ⬜ Provider interface, async and cancellable
- ⬜ Fuzzy matcher with frecency ranking (unit-tested on its own)
- ⬜ Providers: applications, recent applications, files, settings,
  calculator, unit conversion
- ⬜ Full keyboard navigation, result preview pane
- ⬜ Plugin providers over D-Bus
- ⬜ Performance budget: first results under 16ms from first keystroke

**Exit criterion:** launching anything is faster by search than by Dock.

---

## M6 — Desktop ⬜

- ⬜ Wallpaper engine, per-output, original BitUI wallpapers
- ⬜ Desktop icons, drag and drop
- ⬜ Right-click desktop menu
- ⬜ Workspaces and switching
- ⬜ Mission Control-style overview, animated
- ⬜ Application switcher (Alt+Tab) with window previews
- ⬜ `org.freedesktop.Notifications` daemon + Notification Center
- ⬜ Control Center: volume, brightness, network, bluetooth, battery
- ⬜ Keyboard shortcut management UI

---

## M7 — Applications ⬜

- ⬜ Shared BitUI QML style module, so applications match without theming hacks
- ⬜ `bitui-files` — column view, sidebar, quick look, tabs
- ⬜ `bitui-settings` — searchable panes, backed by the same config files
- ⬜ `bitui-terminal`
- ⬜ `xdg-desktop-portal-bitui` — file chooser, screenshot, screencast
- ⬜ Screenshot and screen recording
- ⬜ Lock screen and idle management

---

## M8 — Visual identity ⬜

- ⬜ Original Aqua-inspired design language: pinstripes, gloss, depth, shadows
- ⬜ Original icon set and cursor theme
- ⬜ Original wallpapers
- ⬜ Motion design: spring curves, minimize animation, window open and close
- ⬜ Optional translucency; Liquid Glass remains off by default
- ⬜ Light and dark appearance
- ⬜ Accessibility: contrast, reduced motion, scaling, screen reader
- ⬜ GTK and Qt application style bridges

---

## M9 — Ship ⬜

- ⬜ Arch `PKGBUILD`, Debian packaging, Fedora spec
- ⬜ Display-manager session entry, tested with GDM, SDDM and greetd
- ⬜ CI: build, clippy, test, headless integration run
- ⬜ aarch64 support
- ⬜ User and contributor documentation
- ⬜ Clean-machine install test, from installer to logged-in BitUI session

**Exit criterion:** a Linux machine that has never seen the source tree
installs a package and logs into BitUI.

---

## Order and dependencies

```
M0 ──> M1 ──┬──> M2 (controls)
            ├──> M3 (menu bar) ──┐
            ├──> M4 (dock) ──────┼──> M6 ──> M7 ──> M8 ──> M9
            └──> M5 (search) ────┘
```

M1 is the gate: layer-shell and foreign-toplevel must work before any shell
component is real. M2, M3, M4 and M5 are then largely independent.

## Rules

1. Each milestone builds clean and runs before the next starts.
2. Each milestone is measured against the memory budget in ARCHITECTURE.md §11
   before it is marked done — real numbers from `scripts/measure-memory.sh`,
   recorded in the milestone notes. Over budget means not done.
3. No fake implementations, no static mockups presented as working features.
4. Any feature that cannot work yet is absent, not faked.
5. Code stays modular and documented; a milestone that leaves the tree worse
   is not done.
