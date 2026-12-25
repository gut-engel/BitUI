# BitUI — Architecture

BitUI is an independent, open-source Linux desktop environment. It recreates the
desktop experience, interaction patterns and visual design philosophy of modern
macOS — the Sonoma and Sequoia generation — as an original implementation, on
Wayland.

It is a desktop environment: a compositor, a shell, and a set of system
applications. It is not a theme, a skin, or a collection of extensions for
someone else's desktop.

**Non-goals:** BitUI uses no Apple source code, proprietary assets, artwork,
fonts or trademarks. All icons, wallpapers and branding are original. The visual
philosophy — flat matte surfaces, near-white chrome with hairline separations,
generous corner radii, a single accent colour, restraint, and motion that is
quick and spring-damped — is reimplemented from scratch. It is the *modern*
language, not the glossy, pinstriped one of twenty years ago: no gloss, no
spheres, no bevels, no pinstripes.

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
│  • Server-side decorations: the three window controls             │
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
│  bitui-terminal · bitui-settings · bitui-greeter   (own processes)        │
└──────────────────────────────────────────────────────────────────┘
```

Every box is a separate process. The shell crashing must not take down the
compositor, and vice versa the shell must be restartable without ending the
session.

The **login screen is the same two boxes**, started in greeter mode before any
user session exists, and themed from the same configuration — not a separate
application. §8 has the detail.

### Radios: Wi-Fi and Bluetooth

BitUI implements neither a supplicant nor a Bluetooth stack. It asks the
daemon that is already running — `net.connman.iwd` for Wi-Fi, `org.bluez`
for Bluetooth — and both live behind the same shape, in `compositor/src/net/`
and `compositor/src/bt/`:

* A **worker thread** with its own blocking D-Bus connection. A scan, a
  pairing attempt or a connection can take seconds, and the compositor's
  event loop must never wait for a radio.
* **Commands in** on an ordinary `mpsc` channel, **snapshots out** on a
  calloop channel, so the only thing that touches compositor state is a
  callback on the compositor's own thread.
* A snapshot is only sent when it **differs from the last one**, so a menu
  that is not open costs one D-Bus round trip every four seconds and
  nothing else.
* Which daemon to ask is a **setting** (`[network] backend`,
  `[bluetooth] backend`), because Linux has more than one of each and a
  desktop that only works with one works on half the machines it is
  installed on. Adding NetworkManager means adding a file, not rewriting a
  menu.

Discovery is the one thing that is *not* left running: `StartDiscovery`
makes the adapter hop channels, which on 2.4GHz is the same airtime a
Bluetooth headset is already using. It starts when the menu opens and stops
when it closes.

Pairing a new device is deliberately absent from the menu. It needs a PIN
shown and confirmed at both ends, and a menu that closes when the pointer
leaves it cannot ask for one.

---

## 2. Technology choices, and why

| Layer | Choice | Rationale |
|---|---|---|
| Compositor | **Rust + Smithay 0.7** | Memory safety in the one process whose crash ends the session. Smithay is a library, not a framework, so we own the window-management policy — which is the whole point of BitUI. |
| Shell UI | **Qt 6.12 / QML** | GPU-accelerated scene graph, declarative animation (needed for Dock magnification and spring motion), mature Wayland client support, `QtWaylandClient` gives us layer-shell access. |
| IPC | **D-Bus** | Already the Linux standard. Session bus for shell↔compositor↔apps. |
| Global menu transport | **`com.canonical.AppMenu.Registrar` + `com.canonical.dbusmenu`** | *Existing* infrastructure, already supported by Qt, GTK (via exporter) and Electron. Reinventing it would mean no application ever supports BitUI's menu bar. |
| Window list | **`ext-foreign-toplevel-list-v1`** + BitUI D-Bus for actions | The standardised list protocol, so third-party tools can enumerate BitUI's windows. It is read-only by design, so activate/close/minimize travel over BitUI's own D-Bus instead. See below. |
| Window decoration | **`xdg-decoration-v1`, server-side mode** | The three controls are a BitUI identity feature. They must look and behave identically everywhere, which means the compositor draws them, not the client. |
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

### The menu bar is forced, not offered

No application draws a menu bar inside its own window if BitUI can prevent it.
A global menu bar that only some applications use is worse than none: the bar
changes shape as focus moves, and the desktop stops reading as one system.

BitUI forces export by every mechanism the platform actually provides:

| Toolkit | How it is forced |
|---|---|
| Qt 5/6, Electron, Chromium | They export automatically **when a registrar is on the bus**. Being the registrar is the whole of it. |
| GTK 3/4 | `gtk-shell-shows-menubar` and `gtk-shell-shows-app-menu` set to 1. GTK then hides its own menu bar and exports the model instead. On Wayland these reach the application through the Settings portal, which is why `xdg-desktop-portal-bitui` is not optional. |
| XWayland legacy | `_KDE_NET_WM_APPMENU_SERVICE_NAME` and `_KDE_NET_WM_APPMENU_OBJECT_PATH` set on the window. |

**Where it cannot be forced, and what happens then.** An application that packs
a menu bar widget by hand — rather than declaring a menu model the toolkit owns
— cannot be made to give it up from outside the process. GIMP and Inkscape are
the usual examples. For those, and for applications with no menus at all, the
shell shows a **synthesised menu** built from what it does know: the app
identity (name, icon, About, Preferences and any action the `.desktop` file
declares), plus Window and Help. Those entries are real and work — Quit goes
through the compositor's process-scope tracking. The bar is never empty and
never shows a greyed-out entry that does nothing.

This is stated plainly rather than promised away: "forced" means every
mechanism the toolkit exposes is used, not that a hostile application can be
compelled.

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

## 4. The three window controls

Order, left to right, always: **RED → YELLOW → GREEN**.

| | Control | Behaviour |
|---|---|---|
| 🔴 | **Close** | Ordinary `xdg_toplevel.close`. The application decides what happens; its lifecycle is untouched. **Held down**, it force-quits instead: see below. |
| 🟡 | **Minimize** | Minimizes; the window becomes reachable from the Dock. |
| 🟢 | **Zoom** | Toggles maximize / restore. |

### Where the fourth one went

There were four, with a grey one for the ordinary close and RED reserved for
force-quit. Four controls is one more than any window needs, and the grey one
read as disabled beside the three coloured ones. So RED is the ordinary close,
as it is everywhere else, and force-quit is the same button **held down** for
`HOLD_TO_KILL` while it fills in front of you. A button that fills as you hold
it is a better confirmation than a dialog, because a dialog is dismissed by
reflex and a hold cannot be.

### The controls are not there until you go for them

By default (`appearance.controls_reveal = "hover"`) the controls are hidden,
and slide out when the pointer comes near that corner. While they are hidden
the corner belongs to the **application**: BitUI does not take a click there
until the controls are far enough out to see and aim at
(`controls::REVEAL_ACTIVE`). A control that is invisible must not be
clickable, or the top-left corner of every window becomes a place where
clicks disappear.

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

### There is no titlebar

The controls are drawn by the compositor (`xdg-decoration-v1`, server-side
preferred), but they are **not** drawn on a titlebar, because BitUI has no
titlebar. No strip is reserved above a window: the application's own surface
runs to the top edge of the window, and the three controls are composited onto
its top-left corner. There is no face, no border, no hairline separator and no
window title — nothing that would read as a seam between BitUI's chrome and
the application's.

What follows from that, all of it deliberate:

* **The window title has no home in the window.** It belongs in the global
  menu bar, beside the focused application's menus (§3).
* **There is no strip to drag.** Windows are moved with `Super`+drag and
  resized with `Super`+right-drag, alongside an invisible resize halo at the
  window's edge. `Super` is the modifier every Linux window manager already
  uses for this and the one no toolkit claims.
* **BitUI takes only the four hit areas.** A click one pixel outside them —
  including elsewhere in the small overlay the controls are painted on — goes
  to the application.
* **The controls carry their own contact shadow.** With no titlebar behind
  them they sit on whatever the application draws: a white page, a black
  terminal, a photograph. The shadow and a faint inner ring are what make them
  read as objects on any of those.
* **Separating a window from what is behind it is now the drop shadow's job
  alone**, since there is no frame to do it. That shadow is M8.

Clients that refuse server-side decorations keep their own frame, and the
compositor does not draw a second one on top of it.

#### The notch

The controls float on the window's own content. For an application that
leaves its top-left corner clear that is exactly right, and it is the whole
point of a seamless window. For one that does not it is not: a browser's tab
strip and sidebar button start at the very top of the window, so the four
controls land on top of working controls of the application's own and both
become hard to read and hard to hit.

So BitUI draws a **notch**: an opaque surface under the three controls,
hanging from the window's top-left corner and following that corner's radius,
with its two bottom corners rounded and its top edge square where it meets
the window's own. It is about a hundred pixels wide. The rest of the window's
top edge is untouched.

Reserving a strip across the whole window would also fix the overlap, and
would be a titlebar — the thing BitUI does not have. The notch is the narrow
version of that idea: it costs the application only the corner the controls
were already occupying.

It is opaque on purpose, and everything drawn on it belongs to BitUI: a click
between two controls is consumed rather than passed through, because the
application's pixels there are hidden and a click reaching them would hit
something the user cannot see. Moving a window is still Super+drag from
anywhere; the notch is not a drag handle, because one small region per window
is a worse gesture than one that works everywhere.

Set `appearance.controls_notch = false` for the purely seamless look, and
accept the overlap.

The notch's colour comes from the theme, not from the window underneath it.
Sampling the application's own pixels would blend it in perfectly and costs a
GPU read-back per frame, which the memory and power budgets do not have.

### Rounded corners

With no frame, the only thing left to round is the application's own surface,
so the corners are cut **in the fragment shader as the window is composited**:
the window's rectangle and a radius go in as uniforms, and the sampled alpha is
multiplied by the coverage of a rounded rectangle, antialiased from a signed
distance. No offscreen pass, no second texture, no copy — the cost is a few
instructions per fragment and nothing at all in memory.

A window cut this way is no longer opaque, so it stops claiming an opaque
region; otherwise the damage tracker would skip drawing what is behind the
corners and leave stale pixels there. For the same reason the window is never
offered for direct scanout: a buffer handed straight to a hardware plane would
reach the screen with square corners. Fullscreen windows are not rounded, since
a cut corner on a window that owns the whole output is a hole in the picture.

### The pointer

The compositor draws its own pointer rather than loading a cursor theme, for
the same reason it draws the controls: it must look like BitUI before any
application has started, and on the login screen, where no theme is loaded. It
is BitUI's own artwork — a polygon defined in `shell/cursor.rs`, with rounded
joints, a definite outline and a soft close shadow, in the current idiom rather
than the hard-edged arrow of twenty years ago. It inverts in dark mode, because
a dark pointer on a dark window is as invisible as a white one on a page.

BitUI draws ten silhouettes, one per job rather than one per protocol name:
the arrow, an I-beam, a pointing hand, four double-headed resize arrows, a
four-way move arrow, a crosshair, and a barred circle. Every `cursor-shape`
name a client can ask for maps onto one of those, and a name with no drawing
of its own falls back to the arrow — a pointer that is occasionally too
generic beats one that is missing.

Which one is drawn is decided in this order:

1. **BitUI's own**, when the pointer is over something the compositor owns.
   The invisible resize halo around a window shows the arrow for the edge it
   would drag; the window controls show the plain arrow. This outranks the
   client, because at those points the user is not pointing at the client's
   content at all.
2. **The client's**, through `wl_pointer.set_cursor`. A named shape is drawn
   in BitUI's style. A client that hands over a *surface* of its own pixels —
   a paint program's brush, a game's reticle — gets that surface shown as-is:
   a custom pointer is the application's own artwork and is not BitUI's to
   replace. A client may also hide the pointer entirely.

A client cannot hide the pointer while it is over a window edge or a control,
for the same reason it cannot take the controls away.

Cursor *themes* — loading someone else's artwork from `~/.icons` — remain
unimplemented, and are the last of M1's pointer work.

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
- Liquid Glass **off** by default. The default appearance is BitUI's own flat,
  modern light theme; a dark theme ships alongside it.
- One appearance configuration serves the whole product, the login screen
  included — see §8. There is no separate greeter theme.

---

## 8. Session startup and the login screen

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

### The login screen is the same product

BitUI ships its own login screen, and it is **not a second product**. A greeter
that looks like someone else's software, or that has a parallel theming system
nobody remembers to update, is exactly the seam BitUI exists to remove. So:

* It is the **same compositor binary**, started in greeter mode, and the
  **same shell binary** drawing the UI. No second toolkit, no second window
  system, no duplicated widgets.
* It reads the **same appearance configuration** the desktop does. Changing the
  theme, accent colour, wallpaper or font in System Settings changes the login
  screen, because they are the same keys in the same file. This is the only
  acceptable implementation of "themeable from within the DE".
* It costs what one compositor plus one shell costs — no more. See §11.

```
greetd (session broker, runs as root)
  └─ bitui-greeter session, as the unprivileged `bitui-greeter` user
       └─ bitui-compositor --greeter
            └─ bitui-shell --greeter
                 ├─ user list, password field, session picker, power menu
                 ├─ reads /etc/bitui/appearance.toml  (system default)
                 │        and ~<user>/.config/bitui/appearance.toml when
                 │        readable, so the screen matches the user it greets
                 └─ speaks greetd's JSON protocol over $GREETD_SOCK
```

**Why greetd rather than our own PAM-handling daemon:** authentication running
as root is the single most security-sensitive component a desktop can ship.
greetd already does exactly that job — it owns the PAM conversation, the VT and
the session launch, in about 2000 lines of audited Rust, and it hands the
greeter an unprivileged socket. BitUI supplies the face, not the privilege.
ARCHITECTURE.md's rule against reinventing Linux infrastructure applies here
more than anywhere.

**Why the appearance file is split in two:** the greeter runs before any user
is logged in, so it cannot read a user's home directory as that user. The
system-wide `/etc/bitui/appearance.toml` is what it always has; it is written
by System Settings (through a small polkit-authorised helper) when an
administrator chooses "use my appearance on the login screen". Per-user
preferences are applied after a user is selected, and only when that user's
config is world-readable; otherwise the system default stands.

**What the greeter must not do:** run arbitrary user code, load user fonts or
wallpapers from a path a user controls without validation, or keep a password
in memory a moment longer than the PAM exchange needs.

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
| Login screen (compositor + shell in greeter mode) | 50 MB | 80 MB |

The login screen gets its own line because it is the same two binaries: it is
budgeted *below* the session, not on top of it, since it exits before the
session starts. A greeter that costs more than the desktop it leads to would
be an admission that it is a second product.

### The session ceiling

The whole desktop, idle, must stay **under 1 GB of total PSS including the
graphics driver** on any machine BitUI supports — the user's stated hard limit,
and far above the OWN budgets above, which exist so that the real number has
room for the driver. On the development machine the driver alone accounts for
roughly 200 MB of that, which is why the OWN figures are what milestones are
judged against and TOTAL is reported alongside them.

All figures are PSS (proportional set size): private pages plus a fair share of
shared ones. RSS double-counts shared libraries and VSZ is meaningless for a
process that maps a GPU.

#### Measured, M0

`bitui-compositor` running nested with one mapped client, on the development
machine (RTX 4070 SUPER + Radeon WX 3200, NVIDIA 620.85 + Mesa 26.3):

| | OWN | GPU | LIBS | TOTAL |
|---|---|---|---|---|
| `bitui-compositor` | **13 MB** | 164 MB | 1 MB | 178 MB |

### What a desktop picture costs

The figures above are the default desktop, which is a gradient
evaluated into a 64×64 buffer: sixteen kilobytes however large the
screen. A photograph is the one setting in BitUI that moves the
measured number, and it is worth being plain about why.

| desktop | OWN | against 25 MB |
|---|---|---|
| gradient | 18 MB | ok |
| photograph, naive | 32 MB | **over** |
| photograph, as shipped | 22 MB | ok |

The naive figure is what it cost when the decoded picture, the painted
buffer and a per-frame clone all existed at once. Three changes brought
it back under: the picture is decoded no larger than the largest
screen; the decoded pixels are released as soon as they have been
painted into the buffer, because only the buffer puts the desktop on
the screen; and the lock screen does not draw the picture at all — the
renderer leaves the wallpaper behind it, so there is never a second
copy. `malloc_trim` after decoding hands back what the decoder freed,
which glibc otherwise keeps.

Measured three runs each, idle, nested at 1280x800: the gradient is
18 MB every time; the photograph is 22, 22 and 24. That last figure is
one megabyte under the ceiling, which is tighter than it looks on a
table.

Decoding spikes and then gives the memory back. Peak RSS against
settled RSS, by source file:

| source image | peak RSS | settled RSS | settled OWN |
|---|---|---|---|
| none (gradient) | 218 MB | 218 MB | 18 MB |
| 1920x1080 | 224 MB | 224 MB | 22 MB |
| 3840x2160 | 257 MB | 224 MB | 22 MB |

The steady state does not depend on how large the file is — both
pictures were capped to the screen and held at 1280x720 — but the
momentary cost of decoding does, by 33 MB for a 4K source.

**Known limitation: this has not been measured on a large screen.**
The cap is the largest screen attached, so a 4K monitor holds roughly
four times the pixels: of the order of 12 to 16 MB for the picture
rather than 3.7. A photograph on a 4K desktop will very likely exceed
the 25 MB budget. The fix, when it matters, is to hold the picture at
the resolution it is *displayed* at rather than its own, and to drop
the per-screen cropping that currently requires keeping it whole. It
is a real cost that has been accepted rather than solved.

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
