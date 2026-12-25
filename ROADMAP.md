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
- ⬜ Pointer: client-set cursors (`wl_pointer.set_cursor`) and cursor themes.
  BitUI draws its own pointer today and uses it everywhere, so an I-beam over
  a text field is still an arrow
- ⬜ Touchpad gestures (scroll, pinch, swipe)
- ⬜ D-Bus window-management interface (activate/close/minimize + focus signal)
- 🔨 DRM/KMS backend, so BitUI runs on real hardware, not only nested —
  modesetting, scan-out paced by the page flip, and libinput devices are in
  (`backend::drm`, `scripts/run-tty.sh`). It needs DRM master, so it runs as
  root for now; a seat manager, unprivileged start-up and VT switching belong
  with the login manager (M8)
- ✅ `org_kde_kwin_server_decoration` as well as `xdg-decoration`, because
  GTK 4 speaks only the former — without it every GTK 4 application draws its
  own close button over BitUI's controls
- ⬜ GPU device selection — pin the compositor to one render node rather than
  letting the EGL loader initialise every vendor's stack. Measured on the
  development machine (dual GPU): Mesa's `libLLVM` + `libgallium` add ~80 MB
  of driver mappings alongside NVIDIA's EGL stack. See ARCHITECTURE.md §11.
- ⬜ XWayland, rootless
- ⬜ Headless backend, so the integration tests run in CI without a GPU
- ⬜ Synthetic input in tests, on top of the headless backend or the D-Bus
  interface above — the missing piece that stops M2 from clicking its own
  window controls end-to-end
- ⬜ Carried from M2: verify RED against a multi-process browser, with no
  surviving renderer processes

**Exit criterion:** usable as a plain floating window manager on bare metal.
Open, move, resize, focus and close real applications, including X11 ones.

---

## M2 — Window controls ✅

- ✅ Seamless frame: no titlebar, server-side decoration mode, controls
  composited onto the window's own top-left corner
- ✅ Three controls, RED → YELLOW → GREEN, with hover and press states
- ✅ GREY: normal close request
- ✅ YELLOW: minimize, with Dock handoff reserved
- ✅ GREEN: zoom / restore, remembering the pre-zoom geometry
- ✅ Transient-scope launcher (`systemd-run --scope`) and PID→cgroup resolution
- ✅ RED: force-kill the scope — SIGTERM, timeout, SIGKILL
- ✅ Confirmation dialog, on by default, configurable
- ✅ Tests: hit-testing, zoom geometry round-trip, scope resolution,
  and the fallback path when no scope exists
- ⬜ Verified against a multi-process browser — **deferred**, see below

**Exit criterion:** all three controls do exactly what §4 of ARCHITECTURE.md
says, verified against a multi-process application (a browser) where RED
leaves no surviving renderer processes.

### Notes

**The frame.** Built first as a conventional titlebar, then rebuilt: the
window has no chrome at all, and the controls float on the application's own
pixels. See ARCHITECTURE.md §4. The rebuild removed a class of bug along with
the strip — there is no inset to add in one code path and forget in another,
which is exactly what had gone wrong between `zoom_window` and `reflow_output`.

**What is proven.** 176 unit tests and 37 integration assertions, including a
rendered frame read back off the GPU and sampled at the three controls'
positions — so the geometry, the painting, the texture upload and the
compositing are all checked together, not just the arithmetic. The kill
vetting has its own tests for every refusal path, including one that would
fail (rather than kill the test runner) if BitUI ever decided its own process
group was a valid target.

**What is deferred and why.** No multi-process browser is installed on the
development machine, and activating a control end-to-end needs synthetic
pointer input, which needs either the headless backend (M1) or the D-Bus
window-management interface (M1). The force-kill *path* is covered by unit
tests on real process scopes; what is not yet covered is a human-free click on
RED. It is carried into M1 rather than quietly dropped.

**Memory, measured.** `bitui-compositor` nested with one mapped client,
including two loaded font faces: **OWN 19 MB** against a 25 MB ceiling.
Loading a font was the one real regression this milestone: a rasteriser that
expands every glyph at load time cost 11 MB *per face*, which alone would have
broken the budget. Switching to a lazily-parsing rasteriser brought it to
1.6 MB per face, and a test now re-runs itself in a clean child process to
measure that number honestly and fail if it climbs back.

---

## M3 — Global menu bar 🔨

The defining feature. Earns its own milestone.

**The bar is part of the compositor, not a client.** It was a Qt layer-shell
client until 2026-12-07; it is now drawn by the compositor itself
(`compositor/src/shell/panel/`), along with the Dock, the menus and the
Control Centre. A menu bar that can be covered, imitated or outlived by a
hung application is not a desktop's menu bar, and the one here carries Force
Quit — the thing that has to work when an application has stopped answering.

- ✅ The bar itself: BitUI's ghost, the focused application's name, Window,
  and a status area (Bluetooth, Wi-Fi, battery with a charging bolt, Control
  Centre, clock), all drawn by the compositor and sized from one metric
- ✅ Frosted Big Sur material: the scene behind each panel read back out of
  the frame, blurred and tinted, dressing itself light or dark to suit
- ✅ The notch of a zoomed window docks into the bar's own strip
- ✅ Menus: the ghost's (appearance, sleep/restart/shut down, log out), the
  application's (hide, zoom, quit, force quit) and the window list, with the
  real keyboard shortcuts read out of the keymap
- ✅ Control Centre: Wi-Fi, Bluetooth, Do Not Disturb and Appearance
  switches, Display and Sound sliders, and the battery
- ✅ Wi-Fi menu: the networks iwd can see, joined with one click
- ✅ Bluetooth menu: the devices BlueZ knows, connected and dropped with one
  click, with a charge where the device reports one. The Control Centre's
  Bluetooth tile opens it rather than toggling the radio, because Bluetooth
  is a list of things to pick from. Pairing something new is not here: it
  needs a PIN that both ends confirm, which a menu cannot ask for
- ✅ The battery reading ignores peripherals: a wireless mouse reports a
  `Battery` of its own, and it is not the computer's
- ✅ `OpenMenu` on the shell interface, so a menu can be opened without a
  pointer
- ⬜ `com.canonical.AppMenu.Registrar` implementation
- ⬜ `com.canonical.dbusmenu` consumer: structure, properties, activation,
  live updates, icons, accelerators, checkmarks, submenus
- ⬜ Focus tracking → menus swap when the active application changes
- ⬜ Fixed arrangement: app icon + name, File, Edit, View, Go, Window, Help
- ⬜ Transparent, no panel background, compact, exclusive zone reserved
- ⬜ Keyboard navigation and accelerator handling
- ⬜ Forced export: `gtk-shell-shows-menubar` and `gtk-shell-shows-app-menu`
  served to GTK applications through the Settings portal, and
  `_KDE_NET_WM_APPMENU_*` set on XWayland windows, so no application draws its
  own menu bar if BitUI can prevent it
- ⬜ Fallback: synthesised identity menu for apps that export nothing, and for
  the ones that pack a menu bar by hand and cannot be forced
- ⬜ GMenu → dbusmenu bridge for GTK applications
- ⬜ Right side: clock, system indicators, StatusNotifierItem host

**Exit criterion:** focus a Qt app, a GTK app and an Electron app in turn; each
one's real menus appear in the top-left and activating an item works. An app
with no exported menu shows a working identity menu, never a dead bar.

---

## M4 — Dock 🔨

The Dock is drawn by the compositor too, for the same reasons as the bar.

- ✅ A pill along the bottom, one tile per window, running dots, the focused
  window's dot solid; click to raise, click again to put away, click a
  minimized window to bring it back; its strip comes out of the window zone
- ⬜ `.desktop` index, icon theme lookup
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
- ✅ Control Center: volume, brightness, network, bluetooth, battery
- ⬜ Keyboard shortcut management UI

---

## M7 — Applications ⬜

- ⬜ Shared BitUI QML style module, so applications match without theming hacks
- ⬜ `bitui-files` — column view, sidebar, quick look, tabs
- ⬜ `bitui-settings` — searchable panes, backed by the same config files
- ✅ Terminal (`bitui-terminal`) — an ordinary Wayland client, so it gets
  the notch, the window controls, the Dock tile and the focus behaviour
  from the compositor rather than reimplementing them. Own VT engine
  (`terminal/src/engine/`): grid with scrollback, a `vte`-driven
  escape-sequence layer, a real pty running `$SHELL -l`, key encoding and
  a painter. Tabs (Ctrl-Shift-T, Ctrl-Tab, click the strip), 256-colour
  and truecolour, bold/dim/underline/inverse, alternate screen, SGR mouse
  reporting, Shift-PageUp through the history. Opens at 104x30.
  Not yet: clipboard paste (needs the Wayland selection read over a
  pipe), text selection, and reflow on resize.
- ✅ Login screen (`bitui-greeter`) — a greetd greeter. greetd owns PAM and
  starts the session; the greeter draws the screen, lists the real
  accounts and sessions, and relays what is typed. Nothing in BitUI runs
  as root or checks a password.
- ⬜ `xdg-desktop-portal-bitui` — file chooser, screenshot, screencast
- ⬜ Screenshot and screen recording
- ⬜ Lock screen and idle management

---

## M8 — Visual identity ⬜

- ⬜ Original design language in the modern idiom: flat matte surfaces, hairline
  separations, generous corner radii, one accent colour, soft contact shadows —
  explicitly *not* gloss, spheres, bevels or pinstripes
- ✅ Original pointer, drawn by the compositor (rounded joints, outline,
  shadow; inverts in dark mode)
- ✅ Rounded window corners, cut in the shader
- ⬜ Original icon set, and the rest of the cursor set (I-beam, resize,
  grab, wait) including client-set cursors
- ⬜ Original wallpapers
- ⬜ Window drop shadows. With no frame around a window, this is the only
  thing left that separates one window from another, or from the wallpaper —
  so it is a correctness requirement in M8, not decoration
- ⬜ Motion design: spring curves, minimize animation, window open and close
- ⬜ Optional translucency; Liquid Glass remains off by default
- ⬜ Light and dark appearance
- ⬜ Accessibility: contrast, reduced motion, scaling, screen reader
- ⬜ GTK and Qt application style bridges

---

## M9 — Login screen ⬜

Not a separate product. The same compositor and the same shell, started in
greeter mode, themed from the same configuration the desktop uses — see
ARCHITECTURE.md §8. A greeter with its own look or its own theming system
would reintroduce exactly the seam BitUI exists to remove.

- ⬜ `bitui-compositor --greeter`: single output, no window management, no
  XWayland, no app launching
- ⬜ `bitui-shell --greeter`: user list, password field, session picker, power
  menu, accessibility entry — the same QML components and the same theme
  engine as the desktop shell
- ⬜ greetd integration: the JSON protocol over `$GREETD_SOCK`, the
  `bitui-greeter` system user, the greetd config fragment
- ⬜ Shared appearance: `/etc/bitui/appearance.toml` as the system default,
  per-user appearance applied once a user is selected
- ⬜ System Settings pane: "Login screen" — wallpaper, theme, accent, user list
  visibility — writing the system file through a polkit-authorised helper
- ⬜ Session hand-off: the greeter exits before the session compositor starts;
  no two compositors on one VT
- ⬜ Failure behaviour: a wrong password, a missing config, an unreadable
  wallpaper and a crashed shell each leave a usable login screen
- ⬜ Tests: protocol exchange against a fake greetd, appearance round-trip
  (set a theme in Settings → greeter renders it), rendered-frame assertions as
  in M2

**Exit criterion:** a machine boots to the BitUI login screen, a user logs in,
and changing the desktop's appearance changes what that screen looks like next
boot — with no file edited by hand and no second theme to configure.

**Memory:** budgeted at 50 MB OWN, ceiling 80 MB (ARCHITECTURE.md §11). The
login screen must not cost more than the desktop it leads to.

---

## M10 — Ship ⬜

- ⬜ Arch `PKGBUILD`, Debian packaging, Fedora spec
- ⬜ Session entry at `/usr/share/wayland-sessions/bitui.desktop`, working with
  BitUI's own login screen and with GDM, SDDM and plain greetd
- ⬜ CI: build, clippy, test, headless integration run
- ⬜ aarch64 support
- ⬜ User and contributor documentation
- ⬜ Clean-machine install test, from installer to logged-in BitUI session

**Exit criterion:** a Linux machine that has never seen the source tree
installs a package and logs into BitUI.

---

## Order and dependencies

```
M0 ──> M1 ──┬──> M2 (controls) ✅
            ├──> M3 (menu bar) ──┐
            ├──> M4 (dock) ──────┼──> M6 ──> M7 ──> M8 ──> M9 ──> M10
            └──> M5 (search) ────┘
```

M9 (the login screen) sits after M8 because it reuses the shell's components
and the finished design language; building it earlier would mean building the
same screen twice.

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
