//! BitUI Settings.
//!
//! An ordinary Wayland client with no toolkit. It draws itself with the same
//! canvas and glyph rasteriser the compositor paints the menu bar and the
//! window controls with (`bitui_draw`), so Settings and the desktop are the
//! same material rather than an application themed to look like one.
//!
//! The compositor launches it with a page name — `bitui-settings network` is
//! what the Wi-Fi menu's "Network Settings…" runs — and it opens there.
//!
//! What it edits is the user's `bitui.toml`, in place: see [`model`], which
//! keeps their comments, their ordering and any keys this version has never
//! heard of. The compositor reads that file at startup, so some changes show
//! up on the next run rather than immediately; the ones it watches for take
//! effect as soon as the file is written.

mod icons;
mod model;
mod pictures;
mod shortcuts;
mod install;
mod store;
mod themes;
mod paint;
mod ui;

use std::path::PathBuf;

use bitui_draw::canvas::Canvas;
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::delegate_registry;
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop::EventLoop;
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::registry_handlers;
use smithay_client_toolkit::seat::keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::xdg::window::{
    Window, WindowConfigure, WindowDecorations, WindowHandler,
};
use smithay_client_toolkit::shell::xdg::XdgShell;
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::slot::{Buffer, SlotPool};
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface};
use wayland_client::{Connection, QueueHandle};

use model::Settings;
use ui::{Hit, Pane};

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn".into()),
        )
        .init();

    let pane = std::env::args()
        .nth(1)
        .map(|name| Pane::parse(&name))
        .unwrap_or(Pane::Appearance);

    let Some(fonts) = paint::Fonts::discover() else {
        anyhow::bail!("no usable font was found, so Settings cannot draw anything");
    };

    let path = model::config_path();
    let settings = Settings::load(path.as_deref());
    // Settings is an application like any other: it takes the desktop's
    // interface text size rather than being the one window that ignores it.
    paint::set_text_size(settings.font_size);

    let connection = Connection::connect_to_env()?;
    let (globals, queue) = registry_queue_init(&connection)?;
    let qh = queue.handle();
    let mut event_loop: EventLoop<App> = EventLoop::try_new()?;
    WaylandSource::new(connection.clone(), queue).insert(event_loop.handle())?;

    let compositor = CompositorState::bind(&globals, &qh)
        .map_err(|e| anyhow::anyhow!("wl_compositor is missing: {e}"))?;
    let xdg_shell = XdgShell::bind(&globals, &qh)
        .map_err(|e| anyhow::anyhow!("xdg_shell is missing: {e}"))?;
    let shm = Shm::bind(&globals, &qh)
        .map_err(|e| anyhow::anyhow!("wl_shm is missing: {e}"))?;

    let surface = compositor.create_surface(&qh);
    // Server-side, because BitUI draws the controls for every window itself
    // and Settings must not be the one application that draws its own.
    let window = xdg_shell.create_window(surface, WindowDecorations::RequestServer, &qh);
    window.set_title("Settings");
    window.set_app_id("org.bitui.Settings");
    window.set_min_size(Some((ui::MIN_WIDTH as u32, ui::MIN_HEIGHT as u32)));
    window.commit();

    let pool = SlotPool::new((ui::MIN_WIDTH * ui::MIN_HEIGHT * 4) as usize, &shm)?;

    let mut app = App {
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        output_state: OutputState::new(&globals, &qh),
        shm,
        pool,
        window,
        buffer: None,
        width: ui::MIN_WIDTH,
        height: ui::MIN_HEIGHT,
        configured: false,
        exit: false,
        dirty: true,
        keyboard: None,
        pointer: None,
        pointer_at: None,
        scroll: 0,
        hovered: None,
        dragging: None,
        fonts,
        settings,
        path,
        pane,
        screens: Vec::new(),
        pictures: pictures::discover(),
        apps: shortcuts::installed(),
        preview: None,
        draft: None,
        text_focus: None,
        modifiers: Modifiers::default(),
        themes: ui::ThemeState::default(),
        thumbs: Vec::new(),
        folder_draft: String::new(),
        samples: (String::new(), Vec::new()),
    };

    // What themes are installed, read once at startup for the same
    // reason the pictures are: walking several directories and
    // shelling out to fontconfig is not something to do per frame.
    app.rescan_themes();
    // And the thumbnails for the gallery, from whatever folders
    // the config names.
    app.rescan_pictures();
    app.refresh_samples();

    // Decoded before the first frame, so the Wallpaper page shows the
    // picture the moment it is opened rather than a beat later.
    app.refresh_preview();

    while !app.exit {
        event_loop.dispatch(std::time::Duration::from_millis(16), &mut app)?;
        // Draw here, after the events have been taken in, rather than from
        // a frame callback.
        //
        // This used to rely on `frame()`, which never ran: `draw` never
        // asked for a frame callback, so the compositor had no reason to
        // call one. The window painted once, from the first `configure`,
        // and then froze. Clicks still landed and still changed the
        // settings — they were even written to disk — but nothing on
        // screen ever moved again, so Settings looked completely dead.
        //
        // `dirty` is only ever set by something actually changing, so this
        // is not a spin: an idle Settings draws nothing at all, and a busy
        // one is bounded by the dispatch timeout above.
        if app.dirty && app.configured {
            app.draw(&qh);
        }
    }
    Ok(())
}

/// Ask the compositor to read the config again.
///
/// Settings writes a file; without this the desktop would go on using what
/// it read at login, so every change looked like it had done nothing until
/// the next session. Best-effort on purpose: Settings may be running under
/// another compositor, or BitUI may not be on the bus, and neither is a
/// reason to refuse to save.
fn apply_now() {
    let call = || -> zbus::Result<()> {
        let connection = zbus::blocking::Connection::session()?;
        connection.call_method(
            Some("org.bitui.Compositor1"),
            "/org/bitui/Compositor1",
            Some("org.bitui.Compositor1"),
            "ReloadConfig",
            &(),
        )?;
        Ok(())
    };
    if let Err(error) = call() {
        tracing::debug!(%error, "the compositor did not take the new settings");
    }
}

/// Whether this keysym is a modifier, which is never a shortcut by
/// itself.
fn is_modifier(keysym: Keysym) -> bool {
    matches!(
        keysym,
        Keysym::Shift_L
            | Keysym::Shift_R
            | Keysym::Control_L
            | Keysym::Control_R
            | Keysym::Alt_L
            | Keysym::Alt_R
            | Keysym::Super_L
            | Keysym::Super_R
            | Keysym::Meta_L
            | Keysym::Meta_R
            | Keysym::Caps_Lock
            | Keysym::Num_Lock
            | Keysym::ISO_Level3_Shift
    )
}

/// Name a combination the way the compositor writes it.
///
/// This has to match `Binding::describe` in the compositor exactly,
/// because what Settings writes here is what the compositor parses
/// back: modifiers in the order Ctrl, Alt, Shift, Super, then the xkb
/// name of the key, with a single letter capitalised.
fn describe_key(keysym: Keysym, held: Modifiers) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for (down, name) in [
        (held.ctrl, "Ctrl"),
        (held.alt, "Alt"),
        (held.shift, "Shift"),
        (held.logo, "Super"),
    ] {
        if down {
            parts.push(name.to_owned());
        }
    }
    let name = xkbcommon::xkb::keysym_get_name(xkbcommon::xkb::Keysym::new(keysym.raw()));
    if name.is_empty() || name == "NoSymbol" {
        return None;
    }
    let name = if name.chars().count() == 1 {
        name.to_uppercase()
    } else {
        name
    };
    parts.push(name);
    Some(parts.join("+"))
}

struct App {
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    shm: Shm,
    pool: SlotPool,
    window: Window,
    buffer: Option<Buffer>,
    width: i32,
    height: i32,
    configured: bool,
    exit: bool,
    /// Something changed and the window has to be painted again.
    dirty: bool,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    pointer_at: Option<ui::Point>,
    /// How far the page is scrolled, in pixels. `ui::layout` clamps it to
    /// the page it is given, so it can never run past the last row.
    scroll: i32,
    hovered: Option<Hit>,
    /// The slider the pointer is holding, if any. Dragging keeps reporting
    /// to this row even when the pointer wanders off it, which is what makes
    /// a slider feel attached to the finger rather than to the pixels.
    dragging: Option<ui::Id>,
    fonts: paint::Fonts,
    settings: Settings,
    path: Option<PathBuf>,
    pane: Pane,
    /// The screens the session is driving, by connector name.
    screens: Vec<String>,
    /// Pictures the picker can offer. Found once, at startup: a desktop
    /// that rescans the filesystem on every repaint is a desktop that
    /// stutters, and new pictures are rare enough to need a restart.
    pictures: Vec<std::path::PathBuf>,
    /// Installed applications, for naming what a shortcut starts.
    apps: Vec<(String, String)>,
    /// The chosen picture, decoded small, to show on the Wallpaper
    /// page. `None` until something is chosen, and reloaded only when
    /// the choice changes rather than per frame.
    preview: Option<(std::path::PathBuf, bitui_draw::picture::Picture)>,
    /// The shortcut being put together, if the form is open.
    draft: Option<shortcuts::Draft>,
    /// Which plain text row has the cursor, if any.
    ///
    /// Separate from the shortcut form's own focus: that form is a
    /// thing being built and cancelled, while these are settings
    /// being edited in place.
    text_focus: Option<ui::Id>,
    /// What is held down, for naming a captured combination.
    modifiers: Modifiers,
    /// What the Themes page is working with.
    themes: ui::ThemeState,
    /// Thumbnails for the wallpaper gallery, one slot per picture.
    ///
    /// Decoded small and decoded once. A slot stays `None` if the
    /// file could not be read, so a broken picture costs one empty
    /// tile rather than a retry on every frame.
    thumbs: Vec<Option<bitui_draw::picture::Picture>>,
    /// The folder being typed on the Wallpaper page.
    folder_draft: String,
    /// Sample icons from the chosen icon or cursor theme, and which
    /// theme they came from, so they are rendered once rather than
    /// on every frame.
    samples: (String, Vec<bitui_draw::icons::Icon>),
}

impl App {
    /// Act on a hit: the shortcut form first, then the settings.
    ///
    /// Returns whether the window needs repainting. Only a change the
    /// file should keep is written and sent to the compositor.
    fn handle(&mut self, hit: &ui::Hit) -> bool {
        if let Some((dirty, save)) = self.wallpaper_hit(hit) {
            if save {
                self.save();
            }
            return dirty;
        }
        if let Some((dirty, save)) = self.theme_hit(hit) {
            if save {
                self.save();
            }
            return dirty;
        }
        if let Some((dirty, save)) = self.shortcut_hit(hit) {
            if save {
                self.save();
            }
            return dirty;
        }
        self.apply(hit)
    }

    /// Decode the gallery's thumbnails.
    ///
    /// Tiny — a hundred-odd pixels wide — so a folder of fifty
    /// photographs costs a few hundred kilobytes rather than a few
    /// hundred megabytes. Done once when the list of pictures
    /// changes, never per frame; a slot that fails stays `None` so
    /// a picture that cannot be read is not retried sixty times a
    /// second.
    fn refresh_thumbs(&mut self) {
        let cap = smithay::utils::Size::from((ui::TILE_W * 2, ui::TILE_H * 2));
        self.thumbs = self
            .pictures
            .iter()
            .map(|path| bitui_draw::picture::load(path, cap).ok())
            .collect();
    }

    /// Look again for pictures, in whatever folders are configured.
    fn rescan_pictures(&mut self) {
        let folders = self.settings.wallpaper_folders.clone();
        self.pictures = if folders.is_empty() {
            bitui_draw::picture::find::pictures(&bitui_draw::picture::find::default_folders())
        } else {
            bitui_draw::picture::find::pictures(&folders)
        };
        self.refresh_thumbs();
    }

    /// Handle a hit that belongs to the Wallpaper page's own rows.
    fn wallpaper_hit(&mut self, hit: &ui::Hit) -> Option<(bool, bool)> {
        let (id, index) = match hit {
            ui::Hit::Segment(id, index) => (id, *index),
            _ => return None,
        };
        match id {
            // A tile: cell zero is the gradient, the rest are the
            // pictures in catalogue order.
            ui::Id::WallpaperGallery => {
                self.settings.wallpaper = if index == 0 {
                    None
                } else {
                    self.pictures.get(index - 1).cloned()
                };
                self.refresh_preview();
                Some((true, true))
            }
            ui::Id::WallpaperFolderNew => {
                self.text_focus = Some(ui::Id::WallpaperFolderNew);
                Some((true, false))
            }
            ui::Id::WallpaperFolderAdd => {
                let added = self.add_wallpaper_folder();
                Some((true, added))
            }
            ui::Id::WallpaperFolder(path) => {
                let path = std::path::PathBuf::from(path);
                self.settings.wallpaper_folders.retain(|held| *held != path);
                self.rescan_pictures();
                Some((true, true))
            }
            _ => None,
        }
    }

    /// Add whatever folder has been typed in.
    fn add_wallpaper_folder(&mut self) -> bool {
        let typed = self.folder_draft.trim().to_owned();
        if typed.is_empty() {
            return false;
        }
        let expanded = match typed.strip_prefix("~/") {
            Some(rest) => std::env::var_os("HOME")
                .map(|home| PathBuf::from(home).join(rest))
                .unwrap_or_else(|| PathBuf::from(&typed)),
            None => PathBuf::from(&typed),
        };
        // Already there: adding it twice would show every picture
        // in it twice.
        if self.settings.wallpaper_folders.contains(&expanded) {
            self.folder_draft.clear();
            return false;
        }
        self.settings.wallpaper_folders.push(expanded);
        self.folder_draft.clear();
        self.text_focus = None;
        self.rescan_pictures();
        true
    }

    /// Handle a hit that belongs to the Themes page.
    ///
    /// Separate from [`ui::apply`] because most of this is not a
    /// setting at all: it reads the disk, runs `tar` and talks to a
    /// website, none of which belongs in a pure function over
    /// `Settings`. Returns `(repaint, save)`, or `None` if the hit
    /// was not one of these.
    fn theme_hit(&mut self, hit: &ui::Hit) -> Option<(bool, bool)> {
        use crate::themes::Kind;
        let id = match hit {
            ui::Hit::Toggle(id) | ui::Hit::Segment(id, _) | ui::Hit::Slider(id, _) => id,
            ui::Hit::Pane(_) => return None,
        };
        // Everything else on this page is left to `ui::apply`.
        if !matches!(
            id,
            ui::Id::ThemeKind
                | ui::Id::ThemeChosen
                | ui::Id::ThemeRemove
                | ui::Id::ThemeInstallPath
                | ui::Id::ThemeInstall
                | ui::Id::ThemeSearchText
                | ui::Id::ThemeSearch
                | ui::Id::ThemeResult
                | ui::Id::ThemeDownload
        ) {
            return None;
        }
        let index = match hit {
            ui::Hit::Segment(_, index) => *index,
            _ => 0,
        };

        match id {
            ui::Id::ThemeKind => {
                if index != self.themes.kind {
                    self.themes.kind = index.min(Kind::ALL.len() - 1);
                    // A search for icons says nothing about fonts.
                    self.themes.results.clear();
                    self.themes.result = 0;
                    self.themes.notice.clear();
                }
                self.refresh_samples();
                Some((true, false))
            }
            // Stepping through what is installed, and choosing it.
            ui::Id::ThemeChosen => {
                let installed = self.themes.installed_now().to_vec();
                if installed.is_empty() {
                    return Some((false, false));
                }
                let chosen = installed[index.min(installed.len() - 1)].clone();
                self.set_theme(self.themes.kind(), chosen);
                self.apply_themes();
                self.refresh_samples();
                Some((true, true))
            }
            ui::Id::ThemeRemove => {
                let kind = self.themes.kind();
                let current = self.current_theme(kind).to_owned();
                let Some(data) = crate::themes::data_home() else {
                    return Some((false, false));
                };
                match crate::install::remove(&current, kind, &data) {
                    Ok(()) => {
                        self.themes.notice = format!("Removed {current}.");
                        self.set_theme(kind, String::new());
                        self.rescan_themes();
                        self.apply_themes();
                        Some((true, true))
                    }
                    Err(trouble) => {
                        self.themes.notice = trouble.message();
                        Some((true, false))
                    }
                }
            }
            ui::Id::ThemeInstallPath => {
                self.text_focus = Some(ui::Id::ThemeInstallPath);
                Some((true, false))
            }
            ui::Id::ThemeSearchText => {
                self.text_focus = Some(ui::Id::ThemeSearchText);
                Some((true, false))
            }
            ui::Id::ThemeInstall => {
                self.install_typed_path();
                Some((true, true))
            }
            ui::Id::ThemeResult => {
                if !self.themes.results.is_empty() {
                    self.themes.result = index.min(self.themes.results.len() - 1);
                }
                Some((true, false))
            }
            ui::Id::ThemeSearch => {
                self.search_themes();
                Some((true, false))
            }
            ui::Id::ThemeDownload => {
                self.download_theme();
                Some((true, true))
            }
            _ => None,
        }
    }

    /// What is set for this kind right now.
    fn current_theme(&self, kind: crate::themes::Kind) -> &str {
        use crate::themes::Kind;
        match kind {
            Kind::Icons => &self.settings.icon_theme,
            Kind::Cursors => &self.settings.cursor_theme,
            Kind::Style => &self.settings.style_theme,
            Kind::Fonts => &self.settings.interface_font,
        }
    }

    fn set_theme(&mut self, kind: crate::themes::Kind, name: String) {
        use crate::themes::Kind;
        match kind {
            Kind::Icons => self.settings.icon_theme = name,
            Kind::Cursors => self.settings.cursor_theme = name,
            Kind::Style => self.settings.style_theme = name,
            Kind::Fonts => self.settings.interface_font = name,
        }
    }

    /// Render a few icons from whatever theme is chosen.
    ///
    /// Six is enough to recognise a theme by — a folder, some
    /// documents, a picture, a program — and few enough that
    /// switching between themes with the stepper stays instant.
    /// Rendered once per theme, not per frame: these are SVGs.
    fn refresh_samples(&mut self) {
        use crate::themes::Kind;
        let kind = self.themes.kind();
        let name = match kind {
            Kind::Icons => self.settings.icon_theme.clone(),
            Kind::Cursors => self.settings.cursor_theme.clone(),
            _ => String::new(),
        };
        // A key that changes with the kind too, so stepping from an
        // icon theme to a cursor theme of the same name redraws.
        let key = format!("{kind:?}:{name}");
        if self.samples.0 == key {
            return;
        }
        if name.is_empty() {
            self.samples = (key, Vec::new());
            return;
        }

        let wanted: &[&[&str]] = match kind {
            // The icons somebody would look for to judge a theme:
            // the folder first, because that is the one they will
            // see most.
            Kind::Icons => &[
                &["folder", "inode-directory"],
                &["text-x-generic", "text-plain"],
                &["image-x-generic", "image"],
                &["audio-x-generic", "audio"],
                &["application-pdf", "x-office-document"],
                &["utilities-terminal", "terminal"],
            ],
            // A cursor theme's pictures are in `cursors/`, not in
            // the icon directories, so the theme search will not
            // find them. Shown as the theme's own icon instead,
            // which is what it has.
            Kind::Cursors => &[&["cursors"]],
            _ => &[],
        };

        let mut cache = bitui_draw::icons::Cache::new(Some(name.as_str()));
        let mut icons = Vec::new();
        for names in wanted {
            if let Some(icon) = cache.get(names, ui::SAMPLE_SIDE) {
                icons.push(icon.clone());
            }
        }
        self.samples = (key, icons);
    }

    /// Read what is installed, for every kind.
    ///
    /// Done when the page is opened and after anything is installed
    /// or removed, never per frame: this walks several directories
    /// and shells out to fontconfig, and a settings window that did
    /// that sixty times a second would be a settings window that
    /// hammered the disk.
    fn rescan_themes(&mut self) {
        for (slot, kind) in crate::themes::Kind::ALL.into_iter().enumerate() {
            let search = crate::themes::search_paths(kind);
            self.themes.installed[slot] = crate::themes::installed(kind, &search);
        }
    }

    /// Install whatever path has been typed in.
    fn install_typed_path(&mut self) {
        let typed = self.themes.path.trim().to_owned();
        if typed.is_empty() {
            self.themes.notice = "Type a path first.".to_owned();
            return;
        }
        // `~` is the shell's, not the kernel's, and nobody types the
        // long form.
        let expanded = match typed.strip_prefix("~/") {
            Some(rest) => std::env::var_os("HOME")
                .map(|home| std::path::PathBuf::from(home).join(rest))
                .unwrap_or_else(|| std::path::PathBuf::from(&typed)),
            None => std::path::PathBuf::from(&typed),
        };
        let kind = self.themes.kind();
        let Some(data) = crate::themes::data_home() else {
            self.themes.notice = "There is no home directory to install into.".to_owned();
            return;
        };
        match crate::install::from_path(&expanded, kind, &data) {
            Ok(names) => {
                self.themes.notice = match names.as_slice() {
                    [one] => format!("Installed {one}."),
                    many => format!("Installed {} {}.", many.len(), kind.label().to_lowercase()),
                };
                self.themes.path.clear();
                self.rescan_themes();
                // Choosing it is almost always what was wanted, and
                // a theme installed but not used looks like nothing
                // happened.
                if let Some(first) = names.first() {
                    self.set_theme(kind, first.clone());
                    self.apply_themes();
                }
            }
            Err(trouble) => self.themes.notice = trouble.message(),
        }
    }

    /// Search a source. Only reached with `browse_online` on.
    fn search_themes(&mut self) {
        if !self.settings.browse_online {
            return;
        }
        let kind = self.themes.kind();
        let text = self.themes.search.clone();
        self.themes.notice = "Searching…".to_owned();
        match crate::store::search(crate::store::OPENDESKTOP, kind, &text, 0) {
            Ok(results) => {
                self.themes.notice = if results.is_empty() {
                    "Nothing matched.".to_owned()
                } else {
                    format!("{} found.", results.len())
                };
                self.themes.results = results;
                self.themes.result = 0;
            }
            Err(failed) => {
                self.themes.notice = failed.message();
                self.themes.results.clear();
                self.themes.result = 0;
            }
        }
    }

    /// Fetch and install whichever result is showing.
    fn download_theme(&mut self) {
        if !self.settings.browse_online {
            return;
        }
        let Some(listing) = self.themes.chosen().cloned() else {
            return;
        };
        let kind = self.themes.kind();
        let Some(data) = crate::themes::data_home() else {
            self.themes.notice = "There is no home directory to install into.".to_owned();
            return;
        };
        self.themes.notice = format!("Fetching {}…", listing.name);
        match crate::install::from_listing(&listing, kind, &data) {
            Ok(names) => {
                self.themes.notice = match names.as_slice() {
                    [one] => format!("Installed {one}."),
                    many => format!("Installed {} {}.", many.len(), kind.label().to_lowercase()),
                };
                self.rescan_themes();
                if let Some(first) = names.first() {
                    self.set_theme(kind, first.clone());
                    self.apply_themes();
                }
            }
            Err(trouble) => self.themes.notice = trouble.message(),
        }
    }

    /// Tell the rest of the session what the themes are now.
    ///
    /// Written through the XSettings-style files and `gsettings` where
    /// it is there, because that is what GTK and Qt applications
    /// actually read. Never while `manage` is off.
    fn apply_themes(&mut self) {
        if !self.settings.theme_managing {
            return;
        }
        crate::install::publish(&self.settings);
    }

    /// Handle a hit that belongs to the shortcut form, if it is one.
    ///
    /// Returns whether anything changed, and whether the settings need
    /// saving: opening the form changes the page but not the file, and
    /// writing the file for a keystroke would be absurd.
    fn shortcut_hit(&mut self, hit: &ui::Hit) -> Option<(bool, bool)> {
        use crate::shortcuts::{Draft, Focus};
        let ui::Hit::Segment(id, index) = hit else {
            return None;
        };
        match id {
            ui::Id::KeyboardLayout | ui::Id::KeyboardVariant => {
                self.text_focus = Some(id.clone());
                Some((true, false))
            }
            ui::Id::ShortcutNew => {
                self.draft = Some(Draft::default());
                Some((true, false))
            }
            ui::Id::ShortcutCancel => {
                self.draft = None;
                Some((true, false))
            }
            ui::Id::ShortcutKeys => {
                if let Some(draft) = &mut self.draft {
                    draft.focus = Focus::Keys;
                    draft.problem = None;
                }
                Some((true, false))
            }
            ui::Id::ShortcutCommand => {
                if let Some(draft) = &mut self.draft {
                    draft.focus = Focus::Command;
                }
                Some((true, false))
            }
            ui::Id::ShortcutTarget => {
                let positions = self.apps.len() as i32 + 1;
                if let Some(draft) = &mut self.draft {
                    let step = if *index == 0 { -1 } else { 1 };
                    draft.target =
                        (draft.target as i32 + step).rem_euclid(positions) as usize;
                    // Choosing a command puts the cursor in the field,
                    // because that is the only reason to choose it.
                    draft.focus = if draft.target >= self.apps.len() {
                        Focus::Command
                    } else {
                        Focus::Nothing
                    };
                    draft.problem = None;
                }
                Some((true, false))
            }
            ui::Id::ShortcutSave => {
                let Some(draft) = self.draft.clone() else {
                    return Some((false, false));
                };
                let Some(shortcut) = draft.build(&self.apps) else {
                    if let Some(draft) = &mut self.draft {
                        draft.problem = Some(if draft.keys.is_none() {
                            "Press a key combination first.".to_owned()
                        } else {
                            "Type the command to run.".to_owned()
                        });
                    }
                    return Some((true, false));
                };
                // A key already in use is replaced rather than
                // duplicated: two bindings on one key is a file the
                // compositor cannot act on sensibly, and silently
                // keeping both would be worse than saying so.
                self.settings
                    .shortcuts
                    .retain(|existing| existing.keys != shortcut.keys);
                self.settings.shortcuts.push(shortcut);
                self.settings
                    .shortcuts
                    .sort_by_key(|s| (!s.is_custom(), s.keys.clone()));
                self.draft = None;
                Some((true, true))
            }
            _ => None,
        }
    }

    /// A key pressed while the form is listening for one.
    ///
    /// Returns true if the key was taken by the form, which is what
    /// stops Escape from closing the window mid-capture and stops `q`
    /// from quitting while a command is being typed.
    /// Type into a plain text setting, if one has the cursor.
    ///
    /// Returns whether the key was taken, and whether the settings
    /// changed and so need writing.
    fn text_key(&mut self, event: &KeyEvent) -> Option<bool> {
        let held = self.modifiers;
        let id = self.text_focus.clone()?;
        // What a field will accept. A layout name is a short word; a
        // path is a path, and refusing a space or a dot would make it
        // impossible to type one.
        #[derive(PartialEq)]
        enum Accepts {
            Word,
            Anything,
        }
        let (field, accepts, limit): (&mut String, Accepts, usize) = match id {
            ui::Id::KeyboardLayout => (&mut self.settings.keyboard_layout, Accepts::Word, 32),
            ui::Id::KeyboardVariant => (&mut self.settings.keyboard_variant, Accepts::Word, 32),
            ui::Id::ThemeInstallPath => (&mut self.themes.path, Accepts::Anything, 512),
            ui::Id::ThemeSearchText => (&mut self.themes.search, Accepts::Anything, 64),
            ui::Id::WallpaperFolderNew => (&mut self.folder_draft, Accepts::Anything, 512),
            _ => return None,
        };
        let before = field.clone();
        match event.keysym {
            Keysym::Return | Keysym::KP_Enter => {
                self.text_focus = None;
                // Return in these means "do it": typing a path and
                // then having to find the button is a page that
                // fights you.
                match id {
                    ui::Id::ThemeInstallPath => {
                        self.install_typed_path();
                        self.dirty = true;
                        return Some(true);
                    }
                    ui::Id::ThemeSearchText => {
                        self.search_themes();
                        self.dirty = true;
                        return Some(false);
                    }
                    ui::Id::WallpaperFolderNew => {
                        let added = self.add_wallpaper_folder();
                        self.dirty = true;
                        return Some(added);
                    }
                    _ => {}
                }
            }
            Keysym::Escape | Keysym::Tab => {
                self.text_focus = None;
            }
            Keysym::BackSpace => {
                field.pop();
            }
            _ => {
                let Some(text) = &event.utf8 else {
                    self.dirty = true;
                    return Some(false);
                };
                if held.ctrl || held.logo || held.alt {
                    return Some(false);
                }
                for ch in text.chars() {
                    let allowed = match accepts {
                        // A layout name is a short word: letters,
                        // digits and the odd dash. Anything else is a
                        // typo at best and is silently dropped rather
                        // than written into the config.
                        Accepts::Word => ch.is_ascii_alphanumeric() || ch == '-' || ch == '_',
                        // A path or a search can hold anything
                        // printable, including spaces — but never a
                        // control character or a newline, which do
                        // not belong in either.
                        Accepts::Anything => !ch.is_control(),
                    };
                    if allowed && field.chars().count() < limit {
                        if accepts == Accepts::Word {
                            field.push(ch.to_ascii_lowercase());
                        } else {
                            field.push(ch);
                        }
                    }
                }
            }
        }
        self.dirty = true;
        let changed = match id {
            ui::Id::KeyboardLayout => self.settings.keyboard_layout != before,
            ui::Id::KeyboardVariant => self.settings.keyboard_variant != before,
            // The path and the search box are not settings: they are
            // what is being typed into the page, and the file has no
            // business holding either.
            _ => false,
        };
        Some(changed)
    }

    fn draft_key(&mut self, event: &KeyEvent) -> bool {
        use crate::shortcuts::{self, Focus};
        let held = self.modifiers;
        let Some(draft) = &mut self.draft else {
            return false;
        };
        match draft.focus {
            Focus::Nothing => false,
            Focus::Keys => {
                // A modifier on its own is not a shortcut; keep
                // listening until a real key arrives.
                if is_modifier(event.keysym) {
                    return true;
                }
                if event.keysym == Keysym::Escape {
                    draft.focus = Focus::Nothing;
                    self.dirty = true;
                    return true;
                }
                let Some(keys) = describe_key(event.keysym, held) else {
                    return true;
                };
                if shortcuts::is_refused(&keys) {
                    draft.problem =
                        Some(format!("{keys} on its own is needed elsewhere."));
                } else {
                    draft.problem = shortcuts::clashes_with(&self.settings.shortcuts, &keys)
                        .map(|clash| format!("{keys} already does: {}", clash.action_key()))
                        .or_else(|| {
                            shortcuts::is_bare(&keys).then(|| {
                                format!("{keys} has no modifier, so it will be caught everywhere.")
                            })
                        });
                    draft.keys = Some(keys);
                    draft.focus = Focus::Nothing;
                }
                self.dirty = true;
                true
            }
            Focus::Command => {
                match event.keysym {
                    Keysym::Escape | Keysym::Return | Keysym::KP_Enter => {
                        draft.focus = Focus::Nothing;
                    }
                    Keysym::BackSpace => {
                        draft.command.pop();
                    }
                    _ => {
                        // Only what the key actually produced, so a
                        // modifier combination does not leave stray
                        // letters in the command.
                        let Some(text) = &event.utf8 else {
                            return true;
                        };
                        if held.ctrl || held.logo || held.alt {
                            return true;
                        }
                        for ch in text.chars() {
                            // A command is one line. Control characters
                            // in it would be invisible and would change
                            // what the shell does.
                            if !ch.is_control() && draft.command.chars().count() < 512 {
                                draft.command.push(ch);
                            }
                        }
                    }
                }
                self.dirty = true;
                true
            }
        }
    }

    /// Apply a hit, split-borrowing so the catalogue can be read while
    /// the settings are written.
    fn apply(&mut self, hit: &ui::Hit) -> bool {
        let App {
            settings,
            screens,
            pictures,
            apps,
            draft,
            text_focus,
            themes,
            folder_draft,
            width,
            ..
        } = self;
        let catalogue = ui::Catalogue {
            screens,
            pictures,
            apps,
            draft: draft.as_ref(),
            text_focus: text_focus.clone(),
            themes,
            gallery_width: gallery_width(*width),
            folder_draft,
        };
        let changed = ui::apply(settings, hit, &catalogue);
        if changed {
            // The preview follows the choice, and only when it changes.
            self.refresh_preview();
        }
        changed
    }

    fn catalogue(&self) -> ui::Catalogue<'_> {
        ui::Catalogue {
            screens: &self.screens,
            pictures: &self.pictures,
            apps: &self.apps,
            draft: self.draft.as_ref(),
            text_focus: self.text_focus.clone(),
            themes: &self.themes,
            gallery_width: gallery_width(self.width),
            folder_draft: &self.folder_draft,
        }
    }

    /// Decode the chosen picture for the preview, if it is not already
    /// the one in hand.
    ///
    /// Capped small deliberately. This is a thumbnail in a settings
    /// window, and decoding a 60-megapixel photograph at full size to
    /// show it 200 pixels tall would make Settings cost more than the
    /// compositor it configures.
    fn refresh_preview(&mut self) {
        let Some(path) = self.settings.wallpaper.clone() else {
            self.preview = None;
            return;
        };
        if self.preview.as_ref().is_some_and(|(have, _)| *have == path) {
            return;
        }
        let cap = smithay::utils::Size::from((640, 400));
        match bitui_draw::picture::load(&path, cap) {
            Ok(picture) => self.preview = Some((path, picture)),
            Err(why) => {
                tracing::warn!("cannot show {}: {why}", path.display());
                self.preview = None;
            }
        }
    }

    fn rows(&self) -> Vec<ui::Row> {
        ui::rows(&self.settings, self.pane, &self.catalogue())
    }

    fn layout(&self) -> ui::Layout {
        ui::layout(ui::size(self.width, self.height), &self.rows(), self.scroll)
    }

    /// Write the settings out.
    ///
    /// A failure here is reported and then dropped: Settings carrying on
    /// with the change shown but unsaved is better than Settings
    /// disappearing, and the next change tries again.
    fn save(&self) {
        let Some(path) = self.path.as_ref() else {
            tracing::warn!("no config path, so nothing was written");
            return;
        };
        if let Err(error) = self.settings.save(path) {
            tracing::error!(%error, path = %path.display(), "could not write the settings");
            return;
        }
        // Including this window: dragging the text size slider has to
        // change the text you are dragging it with, not only the rest
        // of the desktop once the compositor reloads.
        paint::set_text_size(self.settings.font_size);
        apply_now();
    }

    fn press(&mut self, point: ui::Point) {
        let rows = self.rows();
        let layout = self.layout();
        let Some(hit) = ui::hit(&layout, &rows, point) else {
            return;
        };
        match &hit {
            Hit::Pane(pane) => {
                if *pane != self.pane {
                    self.pane = *pane;
                    // A new page starts at the top. Keeping the old offset
                    // means a short page opens showing nothing at all.
                    self.scroll = 0;
                    self.dirty = true;
                    // A theme installed since Settings opened — by
                    // the file manager, a package manager, or a
                    // script — should be in the list when the page is
                    // opened, not after a restart.
                    if *pane == Pane::Themes {
                        self.rescan_themes();
                        self.refresh_samples();
                        self.text_focus = None;
                    }
                }
            }
            Hit::Slider(id, _) => {
                self.dragging = Some(id.clone());
                if self.handle(&hit) {
                    self.save();
                    self.dirty = true;
                }
            }
            _ => {
                if self.handle(&hit) {
                    self.save();
                    self.dirty = true;
                }
            }
        }
    }

    /// Follow a drag, or just track what is under the pointer.
    fn motion(&mut self, point: ui::Point) {
        self.pointer_at = Some(point);
        let rows = self.rows();
        let layout = self.layout();

        if let Some(id) = self.dragging.clone() {
            // The row is found by id rather than by what is under the
            // pointer: the pointer has very likely left the row by now.
            if let Some(index) = rows.iter().position(|row| row.id == id) {
                let control = layout.rows[index].control;
                let hit = Hit::Slider(id, ui::fraction_at(control, point.x));
                if self.handle(&hit) {
                    self.save();
                    self.dirty = true;
                }
            }
            return;
        }

        let hovered = ui::hit(&layout, &rows, point);
        if hovered != self.hovered {
            self.hovered = hovered;
            self.dirty = true;
        }
    }

    fn draw(&mut self, qh: &QueueHandle<Self>) {
        if !self.configured {
            return;
        }
        let (width, height) = (self.width, self.height);
        let stride = width * 4;

        let buffer = match self.buffer.take() {
            Some(buffer) => buffer,
            None => {
                match self
                    .pool
                    .create_buffer(width, height, stride, wl_shm::Format::Argb8888)
                {
                    Ok((buffer, _)) => buffer,
                    Err(error) => {
                        tracing::error!(%error, "could not get a buffer to draw into");
                        return;
                    }
                }
            }
        };

        // Worked out before the buffer is taken: `pool.canvas` borrows
        // the pool mutably for as long as the pixels live, and the rows
        // need to read the settings, the pictures and the screens.
        let rows = ui::rows(&self.settings, self.pane, &self.catalogue());
        let layout = ui::layout(ui::size(width, height), &rows, self.scroll);
        let palette = paint::Palette::for_dark(matches!(
            self.settings.theme,
            model::Theme::Dark | model::Theme::Auto
        ));
        let preview = self.preview.as_ref().map(|(_, picture)| picture);
        let thumbs = &self.thumbs;
        let samples = &self.samples.1;
        let names = gallery_names(&self.pictures);
        let pane = self.pane;
        let hovered = self.hovered.clone();
        let fonts = &mut self.fonts;

        let mut buffer = buffer;
        let data = match self.pool.canvas(&buffer) {
            Some(data) => data,
            None => {
                // The compositor still holds the last one. Take a second
                // rather than skip the frame, or a window being dragged
                // stops repainting.
                match self
                    .pool
                    .create_buffer(width, height, stride, wl_shm::Format::Argb8888)
                {
                    Ok((second, data)) => {
                        buffer = second;
                        data
                    }
                    Err(error) => {
                        tracing::error!(%error, "could not get a second buffer");
                        return;
                    }
                }
            }
        };

        if let Some(mut canvas) = Canvas::new(data, width, height) {
            paint::paint(
                &mut canvas,
                fonts,
                &palette,
                pane,
                &rows,
                &layout,
                hovered.as_ref(),
                preview,
                thumbs,
                &names,
                samples,
            );
        }

        let surface = self.window.wl_surface();
        surface.damage_buffer(0, 0, width, height);
        if let Err(error) = buffer.attach_to(surface) {
            tracing::error!(%error, "could not attach the buffer");
        }
        self.window.commit();
        self.buffer = Some(buffer);
        self.dirty = false;
        let _ = qh;
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
        if self.dirty {
            self.draw(qh);
        }
    }

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl WindowHandler for App {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.exit = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        _: &Window,
        configure: WindowConfigure,
        _serial: u32,
    ) {
        let (width, height) = configure.new_size;
        self.width = width.map(|w| w.get() as i32).unwrap_or(ui::MIN_WIDTH).max(ui::MIN_WIDTH);
        self.height = height
            .map(|h| h.get() as i32)
            .unwrap_or(ui::MIN_HEIGHT)
            .max(ui::MIN_HEIGHT);
        // The old buffer is the wrong size now.
        self.buffer = None;
        self.configured = true;
        self.dirty = true;
        self.draw(qh);
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.remember_output(&output);
    }

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.remember_output(&output);
    }

    fn output_destroyed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        if let Some(info) = self.output_state.info(&output) {
            if let Some(name) = info.name {
                self.screens.retain(|screen| *screen != name);
                self.dirty = true;
            }
        }
    }
}

impl App {
    /// Note a screen so the Displays page can list it.
    ///
    /// The connector name is what BitUI keys a screen on everywhere else —
    /// it is stable across reboots, which a wl_output's id is not — so it is
    /// the only part of this that matters.
    fn remember_output(&mut self, output: &wl_output::WlOutput) {
        let Some(info) = self.output_state.info(output) else {
            return;
        };
        let Some(name) = info.name else { return };
        if !self.screens.contains(&name) {
            self.screens.push(name);
            self.screens.sort();
            self.dirty = true;
        }
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        match capability {
            Capability::Keyboard if self.keyboard.is_none() => {
                if let Ok(keyboard) = self.seat_state.get_keyboard(qh, &seat, None) {
                    self.keyboard = Some(keyboard);
                }
            }
            Capability::Pointer if self.pointer.is_none() => {
                if let Ok(pointer) = self.seat_state.get_pointer(qh, &seat) {
                    self.pointer = Some(pointer);
                }
            }
            _ => {}
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        match capability {
            Capability::Keyboard => {
                if let Some(keyboard) = self.keyboard.take() {
                    keyboard.release();
                }
            }
            Capability::Pointer => {
                if let Some(pointer) = self.pointer.take() {
                    pointer.release();
                }
            }
            _ => {}
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        // The form first. While it is listening, Escape means "stop
        // listening" and `q` is a key to bind, not a reason to quit.
        if self.draft_key(&event) {
            return;
        }
        // Then a text setting with the cursor in it, for the same
        // reason: while one is being typed into, `q` is a letter.
        if let Some(changed) = self.text_key(&event) {
            if changed {
                self.save();
            }
            return;
        }
        match event.keysym {
            Keysym::Escape | Keysym::q | Keysym::w => self.exit = true,
            // Up and down walk the sidebar, so Settings is usable without a
            // pointer at all.
            Keysym::Down | Keysym::Up => {
                let here = Pane::ALL.iter().position(|p| *p == self.pane).unwrap_or(0);
                let last = Pane::ALL.len() - 1;
                let next = if event.keysym == Keysym::Down {
                    (here + 1).min(last)
                } else {
                    here.saturating_sub(1)
                };
                if next != here {
                    self.pane = Pane::ALL[next];
                    self.dirty = true;
                }
            }
            _ => {}
        }
    }

    /// Held keys repeat, which is what makes holding Down walk the
    /// sidebar rather than move one row and stop.
    fn repeat_key(
        &mut self,
        conn: &Connection,
        qh: &QueueHandle<Self>,
        keyboard: &wl_keyboard::WlKeyboard,
        serial: u32,
        event: KeyEvent,
    ) {
        self.press_key(conn, qh, keyboard, serial, event);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.modifiers = modifiers;
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            if event.surface != *self.window.wl_surface() {
                continue;
            }
            let point = ui::point(event.position.0 as i32, event.position.1 as i32);
            match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    self.motion(point);
                }
                PointerEventKind::Leave { .. } => {
                    self.pointer_at = None;
                    if self.hovered.take().is_some() {
                        self.dirty = true;
                    }
                }
                PointerEventKind::Press { .. } => self.press(point),
                PointerEventKind::Release { .. } => self.dragging = None,
                // Scrolling the page. `ui::layout` does the clamping, so
                // this only has to keep a number: it cannot scroll past
                // either end, and a page that fits does not move at all.
                PointerEventKind::Axis {
                    vertical,
                    horizontal,
                    ..
                } => {
                    // A wheel reports in discrete notches and a touchpad in
                    // pixels. `discrete` is the notch count when there is
                    // one, and a notch should move about three rows.
                    let step = if vertical.discrete != 0 {
                        vertical.discrete * ui::ROW_HEIGHT
                    } else {
                        vertical.absolute.round() as i32
                    };
                    let sideways = if horizontal.discrete != 0 {
                        horizontal.discrete * ui::ROW_HEIGHT
                    } else {
                        horizontal.absolute.round() as i32
                    };
                    // Horizontal scrolling moves the page too: a mouse with
                    // a tilt wheel, or a touchpad swiped at an angle,
                    // should not simply do nothing.
                    let moved = if step != 0 { step } else { sideways };
                    if moved != 0 {
                        let before = self.layout().scroll;
                        self.scroll = (self.scroll + moved).max(0);
                        // Re-clamp through the layout, so `self.scroll`
                        // never drifts off past the end of a short page and
                        // leaves the first wheel notch back doing nothing.
                        self.scroll = self.layout().scroll;
                        if self.scroll != before {
                            self.dirty = true;
                            // What is under the pointer has moved, even
                            // though the pointer has not.
                            if let Some(at) = self.pointer_at {
                                self.motion(at);
                            }
                        }
                    }
                }
            }
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

delegate_registry!(App);

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

smithay_client_toolkit::delegate_dispatch2!(App);

/// How wide the wallpaper gallery may be in a window this wide.
///
/// The rows have to know before the layout runs — the number of
/// lines of thumbnails decides the row's height — so it is worked
/// out from the window rather than read back out of the layout.
fn gallery_width(window: i32) -> i32 {
    (window - ui::SIDEBAR - 2 * ui::PAD).max(ui::TILE_W)
}

/// What to write under each tile of the gallery, cell zero first.
///
/// Cell zero is the gradient. The rest are the pictures, named the
/// way the stepper names them — the file's own name without its
/// extension, which is what people recognise.
fn gallery_names(pictures: &[PathBuf]) -> Vec<String> {
    let mut names = Vec::with_capacity(pictures.len() + 1);
    names.push("Gradient".to_owned());
    names.extend(pictures.iter().map(|path| pictures::label(path)));
    names
}
