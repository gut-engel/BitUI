//! BitUI Files.
//!
//! An ordinary Wayland client with no toolkit, drawing itself with
//! the same canvas and glyph rasteriser the compositor paints the
//! menu bar with, so it is the same material as the desktop rather
//! than an application themed to match one.
//!
//! The parts that decide anything live in the library beside this
//! file and are tested there: [`bitui_files::entry`] for what is in
//! a folder and in what order, [`bitui_files::ops`] and
//! [`bitui_files::disk`] for copying and deleting, and
//! [`bitui_files::ui`] for where everything is and what a click on
//! it means. What is left here is the Wayland plumbing and the
//! keyboard.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use bitui_draw::canvas::Canvas;
use bitui_draw::text::Font;
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::delegate_registry;
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop::EventLoop;
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::registry_handlers;
use smithay_client_toolkit::seat::keyboard::{
    KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers,
};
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

use bitui_files::archive::{self, Format};
use bitui_files::disk;
use bitui_files::entry::{self, Entry, Order, SortBy};
use bitui_files::history::{self, History};
use bitui_files::ops::{self, Clip, Clipboard};
use bitui_files::paint::{self, Palette, Scene};
use bitui_files::places::{self, Place, Sort};
use bitui_files::ui::{self, Button, Hit, Rect, View};

/// How long two clicks can be apart and still be a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// How often the folder is checked for changes.
const RECHECK: Duration = Duration::from_millis(900);
/// How long a message sits in the status bar.
const NOTICE_FOR: Duration = Duration::from_secs(5);

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn".into()),
        )
        .init();

    let start = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/"));

    let Some(font) = Font::discover(None) else {
        anyhow::bail!("no usable font was found, so Files cannot draw anything");
    };
    let bold = Font::discover_strong(None).or_else(|| Font::discover(None));
    let Some(bold) = bold else {
        anyhow::bail!("no usable font was found");
    };

    let connection = Connection::connect_to_env()?;
    let (globals, queue) = registry_queue_init(&connection)?;
    let qh = queue.handle();
    let mut event_loop: EventLoop<App> = EventLoop::try_new()?;
    WaylandSource::new(connection.clone(), queue).insert(event_loop.handle())?;

    let compositor = CompositorState::bind(&globals, &qh)
        .map_err(|e| anyhow::anyhow!("wl_compositor is missing: {e}"))?;
    let xdg_shell = XdgShell::bind(&globals, &qh)
        .map_err(|e| anyhow::anyhow!("xdg_shell is missing: {e}"))?;
    let shm = Shm::bind(&globals, &qh).map_err(|e| anyhow::anyhow!("wl_shm is missing: {e}"))?;

    let surface = compositor.create_surface(&qh);
    // Server-side, because BitUI draws the controls for every window
    // itself and Files must not be the one application that draws
    // its own.
    let window = xdg_shell.create_window(surface, WindowDecorations::RequestServer, &qh);
    window.set_title("Files");
    window.set_app_id("org.bitui.Files");
    window.set_min_size(Some((ui::MIN_WIDTH as u32, ui::MIN_HEIGHT as u32)));
    window.commit();

    let pool = SlotPool::new((900 * 620 * 4) as usize, &shm)?;

    let mut app = App {
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        output_state: OutputState::new(&globals, &qh),
        shm,
        pool,
        window,
        buffer: None,
        width: 900,
        height: 620,
        configured: false,
        exit: false,
        dirty: true,
        keyboard: None,
        pointer: None,
        pointer_at: None,
        modifiers: Modifiers::default(),
        font,
        bold,
        history: History::new(start),
        all: Vec::new(),
        shown: Vec::new(),
        places: Vec::new(),
        order: Order::default(),
        show_hidden: false,
        view: View::List,
        scroll: 0,
        selected: Vec::new(),
        anchor: None,
        hovered: None,
        hovered_button: None,
        filter: String::new(),
        searching: false,
        renaming: None,
        clipboard: Clipboard::default(),
        notice: None,
        last_click: None,
        band: None,
        pressed_at: None,
        checked: Instant::now(),
        stamp: None,
        menu: None,
        prompt: None,
        icons: bitui_files::loaded::Cache::new(
            std::env::var("BITUI_ICON_THEME").ok().as_deref(),
        ),
        drag: None,
    };
    tracing::info!(theme = app.icons.theme_name(), "icon theme");
    app.reload();

    while !app.exit {
        event_loop.dispatch(Duration::from_millis(16), &mut app)?;
        // The folder can change under us — a download finishing, a
        // build writing files — and a file manager showing a
        // directory as it was a minute ago is worse than useless.
        if app.checked.elapsed() > RECHECK {
            app.checked = Instant::now();
            app.recheck();
        }
        if let Some((_, at)) = app.notice {
            if at.elapsed() > NOTICE_FOR {
                app.notice = None;
                app.dirty = true;
            }
        }
        if app.dirty && app.configured {
            app.draw(&qh);
        }
    }
    Ok(())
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
    dirty: bool,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    pointer_at: Option<(i32, i32)>,
    modifiers: Modifiers,
    font: Font,
    bold: Font,

    history: History,
    /// Everything in the folder, before hiding and sorting.
    all: Vec<Entry>,
    /// What is on screen, in order.
    shown: Vec<Entry>,
    places: Vec<Place>,
    order: Order,
    show_hidden: bool,
    view: View,
    scroll: i32,
    selected: Vec<usize>,
    /// Where a shift-click range starts.
    anchor: Option<usize>,
    hovered: Option<usize>,
    hovered_button: Option<Button>,
    filter: String,
    searching: bool,
    renaming: Option<(usize, String)>,
    clipboard: Clipboard,
    notice: Option<(String, Instant)>,
    last_click: Option<(usize, Instant)>,
    band: Option<(Rect, bool)>,
    /// Where the pointer went down, for a rubber band.
    pressed_at: Option<(i32, i32)>,
    checked: Instant,
    /// What the folder looked like last time, to spot a change
    /// cheaply.
    stamp: Option<(usize, u64)>,
    /// The context menu: where it is, what is in it, and the line
    /// the pointer is over.
    menu: Option<(Rect, Vec<ui::MenuLine>, Option<usize>)>,
    /// A question being asked, and what has been typed so far.
    prompt: Option<(String, String)>,
    /// Icons from the pack the person has installed, if any.
    icons: bitui_files::loaded::Cache,
    /// A drag of files in progress: which entries are in hand,
    /// where the pointer is, and where it would land.
    drag: Option<Drag>,
}

/// Files being dragged.
struct Drag {
    /// Indices into `shown` at the moment the drag began, and the
    /// paths they stood for — the paths are what is acted on, so a
    /// folder that changes underneath mid-drag cannot move the
    /// wrong file.
    indices: Vec<usize>,
    paths: Vec<PathBuf>,
    at: (i32, i32),
    landing: ui::Landing,
}

impl App {
    fn here(&self) -> PathBuf {
        self.history.here().to_path_buf()
    }

    fn say(&mut self, words: impl Into<String>) {
        self.notice = Some((words.into(), Instant::now()));
        self.dirty = true;
    }

    /// Read the folder again and rebuild everything.
    fn reload(&mut self) {
        let here = self.here();
        match entry::read(&here) {
            Ok(entries) => self.all = entries,
            Err(error) => {
                self.all = Vec::new();
                let why = match error.kind() {
                    std::io::ErrorKind::PermissionDenied => "you do not have permission",
                    std::io::ErrorKind::NotFound => "it is not there",
                    _ => "it could not be read",
                };
                let name = here
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| here.to_string_lossy().into_owned());
                self.say(format!("{name}: {why}"));
            }
        }
        self.stamp = Some(self.stamp_of());
        self.places = self.sidebar();
        self.rearrange();
        self.selected.clear();
        self.anchor = None;
        self.renaming = None;
        self.scroll = 0;
        self.dirty = true;
    }

    /// A cheap summary of the folder, to notice a change.
    ///
    /// The count and the newest modification time. Not perfect — a
    /// file replaced by one of the same age would slip past — but
    /// it is one `read_dir` rather than a full comparison, and the
    /// case it misses is vanishingly rare next to the ones it
    /// catches.
    fn stamp_of(&self) -> (usize, u64) {
        let newest = self.all.iter().map(|e| e.modified).max().unwrap_or(0);
        (self.all.len(), newest)
    }

    /// Check for a change without disturbing the selection.
    fn recheck(&mut self) {
        let Ok(entries) = entry::read(&self.here()) else {
            return;
        };
        let newest = entries.iter().map(|e| e.modified).max().unwrap_or(0);
        if self.stamp == Some((entries.len(), newest)) {
            return;
        }
        // Keep the selection by name, since the indices will move.
        let kept: Vec<String> = self
            .selected
            .iter()
            .filter_map(|index| self.shown.get(*index))
            .map(|entry| entry.name.clone())
            .collect();
        self.all = entries;
        self.stamp = Some(self.stamp_of());
        self.rearrange();
        self.selected = self
            .shown
            .iter()
            .enumerate()
            .filter(|(_, entry)| kept.contains(&entry.name))
            .map(|(index, _)| index)
            .collect();
        self.dirty = true;
    }

    fn rearrange(&mut self) {
        self.shown = entry::arrange(&self.all, self.order, self.show_hidden, &self.filter);
    }

    fn sidebar(&self) -> Vec<Place> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"))
            .join("user-dirs.dirs");
        let text = std::fs::read_to_string(&config).ok();
        let mut places = places::standard(&home, text.as_deref(), &|path: &Path| path.is_dir());

        places.push(Place {
            name: "Computer".to_owned(),
            path: PathBuf::from("/"),
            sort: Sort::Computer,
            removable: false,
        });
        if let Some(trash) = ops::trash_directory().map(|t| t.join("files")) {
            if trash.is_dir() {
                places.push(Place {
                    name: "Trash".to_owned(),
                    path: trash,
                    sort: Sort::Trash,
                    removable: false,
                });
            }
        }
        let table = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
        places.extend(places::mounts(&table));
        places
    }

    /// Lay the window out as it currently is.
    fn layout(&mut self) -> ui::Layout {
        let crumbs = history::crumbs(self.history.here());
        let widths: Vec<i32> = crumbs
            .iter()
            .map(|(name, _)| self.font.measure(name, 13.0))
            .collect();
        ui::layout(
            self.width,
            self.height,
            &self.places,
            &widths,
            self.shown.len(),
            self.view,
            self.scroll,
            self.searching,
        )
    }

    fn go(&mut self, to: PathBuf) {
        if !to.is_dir() {
            return;
        }
        self.history.go(to);
        self.filter.clear();
        self.reload();
    }

    /// Open a file with whatever the desktop uses for it.
    fn open(&mut self, path: &Path) {
        // Detached, so closing Files does not close what it opened,
        // and with the output thrown away so a chatty application
        // does not write over this one's log.
        let outcome = std::process::Command::new("xdg-open")
            .arg(path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        if outcome.is_err() {
            self.say("Nothing is set up to open that.");
        }
    }

    /// The paths currently selected.
    fn chosen(&self) -> Vec<PathBuf> {
        self.selected
            .iter()
            .filter_map(|index| self.shown.get(*index))
            .map(|entry| entry.path.clone())
            .collect()
    }

    fn select_only(&mut self, index: usize) {
        self.selected = vec![index];
        self.anchor = Some(index);
    }

    fn activate(&mut self, index: usize) {
        let Some(item) = self.shown.get(index).cloned() else {
            return;
        };
        if item.is_dir {
            self.go(item.path);
        } else if archive::is_unpackable(&item.name) {
            self.unpack(&item.path);
        } else {
            self.open(&item.path);
        }
    }

    // ---- the things the toolbar and the keyboard do ----

    fn new_folder(&mut self) {
        let here = self.here();
        match disk::create_folder(&here, "untitled folder") {
            Ok(path) => {
                self.reload();
                // Put the cursor in the new folder's name, which is
                // the only reason anyone makes one.
                if let Some(index) = self.shown.iter().position(|e| e.path == path) {
                    self.select_only(index);
                    self.renaming = Some((index, self.shown[index].name.clone()));
                    self.scroll_to(index);
                }
            }
            Err(trouble) => self.say(trouble.message()),
        }
    }

    fn start_rename(&mut self) {
        let Some(index) = self.selected.first().copied() else {
            return;
        };
        let Some(entry) = self.shown.get(index) else {
            return;
        };
        self.renaming = Some((index, entry.name.clone()));
        self.dirty = true;
    }

    fn finish_rename(&mut self, keep: bool) {
        let Some((index, text)) = self.renaming.take() else {
            return;
        };
        self.dirty = true;
        if !keep {
            return;
        }
        let Some(entry) = self.shown.get(index).cloned() else {
            return;
        };
        if text == entry.name {
            return;
        }
        match disk::rename(&entry.path, &text) {
            Ok(path) => {
                self.reload();
                if let Some(at) = self.shown.iter().position(|e| e.path == path) {
                    self.select_only(at);
                }
            }
            Err(trouble) => self.say(trouble.message()),
        }
    }

    fn copy(&mut self, action: Clip) {
        let chosen = self.chosen();
        if chosen.is_empty() {
            return;
        }
        let count = chosen.len();
        self.clipboard.set(chosen, action);
        let verb = if action == Clip::Cut { "cut" } else { "copied" };
        let what = if count == 1 { "item" } else { "items" };
        self.say(format!("{count} {what} {verb}"));
    }

    fn paste(&mut self) {
        if self.clipboard.is_empty() {
            return;
        }
        let here = self.here();
        let sources = self.clipboard.paths.clone();
        let action = self.clipboard.action.unwrap_or(Clip::Copy);
        let troubles = disk::paste(&sources, &here, action);
        if action == Clip::Cut {
            self.clipboard.clear();
        }
        self.reload();
        if let Some(first) = troubles.first() {
            let rest = troubles.len() - 1;
            if rest > 0 {
                self.say(format!("{} (and {rest} more)", first.message()));
            } else {
                self.say(first.message());
            }
        }
    }

    /// Delete, to the trash unless `outright`.
    fn delete(&mut self, outright: bool) {
        let chosen = self.chosen();
        if chosen.is_empty() {
            return;
        }
        let count = chosen.len();
        let mut trouble = None;
        let mut gone_for_good = false;
        for path in &chosen {
            let outcome = if outright {
                disk::remove(path).map(|_| false)
            } else {
                disk::trash(path)
            };
            match outcome {
                Ok(trashed) => gone_for_good |= !trashed,
                Err(problem) => {
                    if trouble.is_none() {
                        trouble = Some(problem.message());
                    }
                }
            }
        }
        self.reload();
        match trouble {
            Some(message) => self.say(message),
            None => {
                let what = if count == 1 { "item" } else { "items" };
                if outright || gone_for_good {
                    self.say(format!("{count} {what} deleted"));
                } else {
                    self.say(format!("{count} {what} moved to the trash"));
                }
            }
        }
    }

    fn pack(&mut self, format: Format) {
        let names: Vec<String> = self
            .selected
            .iter()
            .filter_map(|index| self.shown.get(*index))
            .map(|entry| entry.name.clone())
            .collect();
        if names.is_empty() {
            self.say("Nothing is selected to compress.");
            return;
        }
        let here = self.here();
        let into = ops::free_name(
            &archive::archive_name(&names, &here, format),
            &ops::names_in(&here),
        );
        let command = archive::pack(&here, &names, &into, format);
        self.say(format!("Compressing into {into}…"));
        match run(&command.program, &command.args, Some(&command.working_directory)) {
            Ok(true) => {
                self.reload();
                self.say(format!("Compressed into {into}"));
            }
            Ok(false) => self.say(format!("{} could not make the archive", command.program)),
            Err(_) => self.say(format!(
                "{} is not installed, so this cannot compress",
                command.program
            )),
        }
    }

    fn unpack(&mut self, archive_path: &Path) {
        let Some(parent) = archive_path.parent() else {
            return;
        };
        let Some(into) = archive::unpack_destination(archive_path, &ops::names_in(parent)) else {
            return;
        };
        if std::fs::create_dir_all(&into).is_err() {
            self.say("Could not make a folder to unpack into.");
            return;
        }
        let Some(command) = archive::unpack(archive_path, &into) else {
            self.open(archive_path);
            return;
        };
        match run(&command.program, &command.args, None) {
            Ok(true) => {
                self.reload();
                let name = into.file_name().unwrap_or_default().to_string_lossy();
                self.say(format!("Unpacked into {name}"));
            }
            Ok(false) => {
                // A folder was made and nothing went in it.
                let _ = std::fs::remove_dir(&into);
                self.say(format!("{} could not open the archive", command.program));
            }
            Err(_) => {
                let _ = std::fs::remove_dir(&into);
                self.say(format!(
                    "{} is not installed, so this cannot be unpacked",
                    command.program
                ));
            }
        }
    }

    /// Keep an item in view when the keyboard moves to it.
    fn scroll_to(&mut self, index: usize) {
        let layout = self.layout();
        let Some(rect) = layout.items.get(index).copied() else {
            return;
        };
        if rect.y < layout.content.y {
            self.scroll -= layout.content.y - rect.y;
        } else if rect.bottom() > layout.content.bottom() {
            self.scroll += rect.bottom() - layout.content.bottom();
        }
        self.scroll = self.scroll.clamp(0, layout.furthest());
        self.dirty = true;
    }

    fn move_cursor(&mut self, by: i32, extend: bool) {
        if self.shown.is_empty() {
            return;
        }
        let from = self.selected.last().copied().unwrap_or(0) as i32;
        let to = (from + by).clamp(0, self.shown.len() as i32 - 1) as usize;
        if extend {
            let anchor = self.anchor.unwrap_or(to);
            let (low, high) = (anchor.min(to), anchor.max(to));
            self.selected = (low..=high).collect();
            // The end being moved has to stay last, or the next
            // step would come from the wrong end of the range.
            if to < anchor {
                self.selected.reverse();
            }
        } else {
            self.select_only(to);
        }
        self.scroll_to(to);
    }

    // ---- input ----

    /// Let go of a drag: work out where it landed and do it.
    fn finish_drag(&mut self) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        self.dirty = true;
        let destination = match &drag.landing {
            ui::Landing::Item(index) => self.shown.get(*index).map(|entry| entry.path.clone()),
            ui::Landing::Place(index) => self.places.get(*index).map(|place| place.path.clone()),
            // Dropping into the folder the files are already in is
            // not a mistake to report, it is simply nothing.
            ui::Landing::Here | ui::Landing::Nowhere => None,
        };
        let Some(destination) = destination else {
            return;
        };
        if drag.paths.iter().any(|path| path.parent() == Some(destination.as_path())) {
            // At least one is already there. Dropping a selection
            // back where it came from should do nothing rather
            // than make copies of everything.
            if drag
                .paths
                .iter()
                .all(|path| path.parent() == Some(destination.as_path()))
            {
                return;
            }
        }

        let action = if ui::drop_action(
            same_filesystem(drag.paths.first(), &destination),
            self.modifiers.ctrl,
            self.modifiers.shift,
        ) == ui::Drop::Copy
        {
            Clip::Copy
        } else {
            Clip::Cut
        };

        let count = drag.paths.len();
        let troubles = disk::paste(&drag.paths, &destination, action);
        self.reload();
        match troubles.first() {
            Some(first) => {
                let rest = troubles.len() - 1;
                if rest > 0 {
                    self.say(format!("{} (and {rest} more)", first.message()));
                } else {
                    self.say(first.message());
                }
            }
            None => {
                let what = if count == 1 { "item" } else { "items" };
                let verb = if action == Clip::Copy { "Copied" } else { "Moved" };
                let where_ = destination
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| destination.to_string_lossy().into_owned());
                self.say(format!("{verb} {count} {what} to {where_}"));
            }
        }
    }

    fn on_click(&mut self, at: (i32, i32), right: bool) {
        self.dirty = true;
        // A question takes every click until it is answered.
        if self.prompt.is_some() {
            return;
        }
        // An open menu takes the click, whether it was on one of
        // its lines or anywhere else — clicking away closes it,
        // which is what a menu is expected to do.
        if let Some((menu, lines, _)) = self.menu.take() {
            if let Some(action) = ui::menu_hit(menu, &lines, at) {
                self.run_action(action);
            }
            return;
        }

        let layout = self.layout();
        let Some(hit) = ui::hit(&layout, at) else {
            return;
        };
        if right {
            // The click selects first where it needs to, so the
            // menu acts on what was clicked.
            if let Hit::Item(index) = hit {
                if !self.selected.contains(&index) {
                    self.select_only(index);
                }
            }
            self.open_menu(at, matches!(hit, Hit::Item(_)));
            return;
        }
        // Any click outside the name being typed commits it, the
        // way every other application does.
        if !matches!(hit, Hit::Item(_)) || self.renaming.is_some() {
            let renaming_this = matches!((&self.renaming, &hit), (Some((a, _)), Hit::Item(b)) if a == b);
            if !renaming_this {
                self.finish_rename(true);
            }
        }

        match hit {
            Hit::Button(button) => self.on_button(button),
            Hit::Place(index) => {
                if let Some(place) = self.places.get(index) {
                    let path = place.path.clone();
                    self.go(path);
                }
            }
            Hit::Crumb(index) => {
                let crumbs = history::crumbs(self.history.here());
                if let Some((_, path)) = crumbs.get(index) {
                    let path = path.clone();
                    self.go(path);
                }
            }
            Hit::Column(by) => self.sort_by(by),
            Hit::Search => {
                self.searching = true;
            }
            Hit::Item(index) => {
                if right {
                    if !self.selected.contains(&index) {
                        self.select_only(index);
                    }
                    return;
                }
                if self.modifiers.ctrl {
                    if let Some(at) = self.selected.iter().position(|i| *i == index) {
                        self.selected.remove(at);
                    } else {
                        self.selected.push(index);
                        self.anchor = Some(index);
                    }
                    return;
                }
                if self.modifiers.shift {
                    let anchor = self.anchor.unwrap_or(index);
                    let (low, high) = (anchor.min(index), anchor.max(index));
                    self.selected = (low..=high).collect();
                    return;
                }
                // A second click on the same row, soon enough.
                let twice = self
                    .last_click
                    .map(|(last, when)| last == index && when.elapsed() < DOUBLE_CLICK)
                    .unwrap_or(false);
                self.last_click = Some((index, Instant::now()));
                if twice {
                    self.last_click = None;
                    self.activate(index);
                } else {
                    self.select_only(index);
                }
            }
            Hit::Background => {
                if !right && !self.modifiers.ctrl && !self.modifiers.shift {
                    self.selected.clear();
                    self.anchor = None;
                }
            }
        }
    }

    /// Put a context menu where the pointer is.
    fn open_menu(&mut self, at: (i32, i32), on_item: bool) {
        let is_archive = self
            .selected
            .first()
            .and_then(|index| self.shown.get(*index))
            .map(|entry| archive::is_unpackable(&entry.name))
            .unwrap_or(false);
        let lines = ui::menu_for(
            on_item,
            is_archive,
            self.selected.len(),
            !self.clipboard.is_empty(),
            self.show_hidden,
        );
        // Wide enough for the longest line it holds, so nothing in
        // a menu is ever ellipsised.
        let width = lines
            .iter()
            .flatten()
            .map(|action| {
                let keys = action.shortcut();
                let gap = if keys.is_empty() { 0 } else { 24 };
                self.font.measure(action.label(), 12.5)
                    + gap
                    + self.font.measure(keys, 11.0)
            })
            .max()
            .unwrap_or(120)
            + 36;
        let height = ui::menu_height(&lines);
        let window = Rect::new(0, 0, self.width, self.height);
        let rect = ui::menu_rect(at, width, height, window);
        self.menu = Some((rect, lines, None));
        self.dirty = true;
    }

    fn run_action(&mut self, action: ui::Action) {
        use ui::Action;
        match action {
            Action::Open => {
                if let Some(index) = self.selected.first().copied() {
                    self.activate(index);
                }
            }
            Action::Extract => {
                if let Some(path) = self
                    .selected
                    .first()
                    .and_then(|index| self.shown.get(*index))
                    .map(|entry| entry.path.clone())
                {
                    self.unpack(&path);
                }
            }
            Action::Rename => self.start_rename(),
            Action::Copy => self.copy(Clip::Copy),
            Action::Cut => self.copy(Clip::Cut),
            Action::Paste => self.paste(),
            Action::CompressZip => self.pack(Format::Zip),
            Action::CompressTarGz => self.pack(Format::TarGz),
            Action::Trash => self.delete(false),
            Action::Delete => self.delete(true),
            Action::NewFolder => self.new_folder(),
            Action::NewFile => self.new_file(),
            Action::SelectAll => {
                self.selected = (0..self.shown.len()).collect();
                self.anchor = Some(0);
            }
            Action::Refresh => self.reload(),
            Action::ToggleHidden => self.on_button(Button::Hidden),
            Action::ConnectServer => {
                self.prompt = Some((
                    "Connect to a server, for example sftp://someone@host/srv".to_owned(),
                    "sftp://".to_owned(),
                ));
            }
            Action::Properties => self.properties(),
        }
    }

    fn new_file(&mut self) {
        let here = self.here();
        match disk::create_file(&here, "untitled") {
            Ok(path) => {
                self.reload();
                if let Some(index) = self.shown.iter().position(|e| e.path == path) {
                    self.select_only(index);
                    self.renaming = Some((index, self.shown[index].name.clone()));
                    self.scroll_to(index);
                }
            }
            Err(trouble) => self.say(trouble.message()),
        }
    }

    /// Say what is known about the selection, in the status bar.
    ///
    /// Not a window of its own: what a file manager can say about a
    /// file without walking the disk is one line's worth, and a
    /// dialog to hold one line is a dialog in the way.
    fn properties(&mut self) {
        let chosen: Vec<&Entry> = self
            .selected
            .iter()
            .filter_map(|index| self.shown.get(*index))
            .collect();
        let words = match chosen.as_slice() {
            [] => "Nothing is selected.".to_owned(),
            [one] => {
                let size = if one.is_dir {
                    "folder".to_owned()
                } else {
                    entry::size_label(one.size)
                };
                let when = entry::time_label(one.modified, SystemTime::now());
                let link = if one.is_link { ", alias" } else { "" };
                format!(
                    "{} — {}, {}, changed {when}{link}",
                    one.name,
                    one.kind.label(),
                    size
                )
            }
            many => {
                let bytes: u64 = many.iter().map(|entry| entry.size).sum();
                let folders = many.iter().filter(|entry| entry.is_dir).count();
                format!(
                    "{} items ({folders} folders), {} in files",
                    many.len(),
                    entry::size_label(bytes)
                )
            }
        };
        self.say(words);
    }

    /// Mount a server and go to it.
    fn connect(&mut self, address: &str) {
        let server = match bitui_files::remote::parse(address) {
            Ok(server) => server,
            Err(bad) => {
                self.say(bad.message());
                return;
            }
        };
        let Some(root) = bitui_files::remote::mount_root() else {
            self.say("There is nowhere to put the connection.");
            return;
        };
        let at = root.join(bitui_files::remote::mount_name(&server));
        if std::fs::create_dir_all(&at).is_err() {
            self.say("Could not make a place to connect into.");
            return;
        }
        // Already connected: just go there, rather than mounting a
        // second time over the top.
        if std::fs::read_dir(&at).map(|mut d| d.next().is_some()).unwrap_or(false) {
            self.go(at);
            return;
        }
        let command = bitui_files::remote::mount(&server, &at, false);
        self.say(format!("Connecting to {}…", server.host));
        match run(&command.program, &command.args, None) {
            Ok(true) => {
                self.places = self.sidebar();
                self.go(at);
                self.say(format!("Connected to {}", server.host));
            }
            Ok(false) => {
                let _ = std::fs::remove_dir(&at);
                self.say(format!(
                    "{} could not connect — check the address, and that your key is loaded",
                    command.program
                ));
            }
            Err(_) => {
                let _ = std::fs::remove_dir(&at);
                self.say(format!(
                    "{} is not installed, so this cannot connect",
                    command.program
                ));
            }
        }
    }

    fn on_button(&mut self, button: Button) {
        match button {
            Button::Back => {
                if let Some(path) = self.history.back().map(Path::to_path_buf) {
                    let _ = path;
                    self.filter.clear();
                    self.reload();
                }
            }
            Button::Forward => {
                if self.history.forward().is_some() {
                    self.filter.clear();
                    self.reload();
                }
            }
            Button::Up => {
                if let Some(parent) = self.history.parent() {
                    self.go(parent);
                }
            }
            Button::NewFolder => self.new_folder(),
            Button::View => {
                self.view = match self.view {
                    View::List => View::Icons,
                    View::Icons => View::List,
                };
                self.scroll = 0;
            }
            Button::Hidden => {
                self.show_hidden = !self.show_hidden;
                self.rearrange();
                self.selected.clear();
            }
            Button::Search => {
                self.searching = !self.searching;
                if !self.searching && !self.filter.is_empty() {
                    self.filter.clear();
                    self.rearrange();
                    self.selected.clear();
                }
            }
        }
    }

    fn sort_by(&mut self, by: SortBy) {
        if self.order.by == by {
            self.order.descending = !self.order.descending;
        } else {
            self.order.by = by;
            // Names read best going up and everything else going
            // down: nobody sorts by date to see the oldest first.
            self.order.descending = by != SortBy::Name;
        }
        let kept: Vec<String> = self
            .selected
            .iter()
            .filter_map(|index| self.shown.get(*index))
            .map(|entry| entry.name.clone())
            .collect();
        self.rearrange();
        self.selected = self
            .shown
            .iter()
            .enumerate()
            .filter(|(_, entry)| kept.contains(&entry.name))
            .map(|(index, _)| index)
            .collect();
    }

    fn on_key(&mut self, event: &KeyEvent) {
        self.dirty = true;
        // A question takes every key until it is answered.
        if self.prompt.is_some() {
            self.prompt_key(event);
            return;
        }
        // Escape lets go of a drag without dropping it.
        if self.drag.is_some() && event.keysym == Keysym::Escape {
            self.drag = None;
            self.pressed_at = None;
            return;
        }
        // Escape closes an open menu before it does anything else.
        if self.menu.is_some() {
            self.menu = None;
            if event.keysym == Keysym::Escape {
                return;
            }
        }
        // A name being typed takes every key, or `q` would quit
        // while renaming.
        if self.renaming.is_some() {
            self.rename_key(event);
            return;
        }
        if self.searching && self.search_key(event) {
            return;
        }

        let held = self.modifiers;
        match event.keysym {
            Keysym::q | Keysym::w if held.ctrl => self.exit = true,
            Keysym::Escape => {
                if self.searching {
                    self.searching = false;
                    self.filter.clear();
                    self.rearrange();
                    self.selected.clear();
                } else if !self.selected.is_empty() {
                    self.selected.clear();
                } else {
                    self.exit = true;
                }
            }
            Keysym::f if held.ctrl => {
                self.searching = true;
            }
            Keysym::l if held.ctrl => {
                self.searching = true;
            }
            Keysym::c if held.ctrl => self.copy(Clip::Copy),
            Keysym::x if held.ctrl => self.copy(Clip::Cut),
            Keysym::v if held.ctrl => self.paste(),
            Keysym::a if held.ctrl => {
                self.selected = (0..self.shown.len()).collect();
                self.anchor = Some(0);
            }
            Keysym::h if held.ctrl => {
                self.show_hidden = !self.show_hidden;
                self.rearrange();
                self.selected.clear();
            }
            Keysym::n if held.ctrl && held.shift => self.new_folder(),
            Keysym::r if held.ctrl => self.reload(),
            Keysym::F5 => self.reload(),
            Keysym::F2 => self.start_rename(),
            Keysym::i if held.ctrl => self.properties(),
            Keysym::Menu => {
                // The menu key opens the menu where the selection
                // is, so the whole thing works without a pointer.
                let layout = self.layout();
                let at = self
                    .selected
                    .first()
                    .and_then(|index| layout.items.get(*index))
                    .map(|rect| (rect.x + 40, rect.y + rect.h))
                    .unwrap_or((layout.content.x + 40, layout.content.y + 20));
                let on_item = !self.selected.is_empty();
                self.open_menu(at, on_item);
            }
            Keysym::Delete | Keysym::KP_Delete => self.delete(held.shift),
            Keysym::BackSpace => {
                if let Some(parent) = self.history.parent() {
                    self.go(parent);
                }
            }
            Keysym::Left if held.alt => self.on_button(Button::Back),
            Keysym::Right if held.alt => self.on_button(Button::Forward),
            Keysym::Up if held.alt => self.on_button(Button::Up),
            Keysym::Down | Keysym::Up | Keysym::Left | Keysym::Right => {
                let step = match (event.keysym, self.view) {
                    (Keysym::Down, View::List) => 1,
                    (Keysym::Up, View::List) => -1,
                    (Keysym::Right, View::List) => 1,
                    (Keysym::Left, View::List) => -1,
                    (Keysym::Right, View::Icons) => 1,
                    (Keysym::Left, View::Icons) => -1,
                    // In icon view, up and down move a whole row.
                    (direction, View::Icons) => {
                        let per_row = ((self.width - ui::SIDEBAR - ui::PAD) / ui::TILE_W).max(1);
                        if direction == Keysym::Down {
                            per_row
                        } else {
                            -per_row
                        }
                    }
                    _ => 0,
                };
                self.move_cursor(step, held.shift);
            }
            Keysym::Home => self.move_cursor(-(self.shown.len() as i32), held.shift),
            Keysym::End => self.move_cursor(self.shown.len() as i32, held.shift),
            Keysym::Page_Down | Keysym::Page_Up => {
                let page = ((self.height - ui::TOOLBAR - ui::STATUS) / ui::ROW).max(1);
                let by = if event.keysym == Keysym::Page_Down {
                    page
                } else {
                    -page
                };
                self.move_cursor(by, held.shift);
            }
            Keysym::Return | Keysym::KP_Enter => {
                if let Some(index) = self.selected.first().copied() {
                    self.activate(index);
                }
            }
            Keysym::space => {
                if let Some(index) = self.selected.first().copied() {
                    if let Some(entry) = self.shown.get(index) {
                        let path = entry.path.clone();
                        self.open(&path);
                    }
                }
            }
            _ => {
                // Typing a letter jumps to the next name starting
                // with it, which is how every list in every file
                // manager has worked for thirty years.
                if held.ctrl || held.alt || held.logo {
                    return;
                }
                let Some(text) = &event.utf8 else { return };
                let Some(first) = text.chars().next() else {
                    return;
                };
                if first.is_control() {
                    return;
                }
                self.jump_to(first);
            }
        }
    }

    /// Jump to the next entry beginning with this letter.
    fn jump_to(&mut self, letter: char) {
        let letter = letter.to_lowercase().next().unwrap_or(letter);
        let from = self.selected.last().copied().map(|at| at + 1).unwrap_or(0);
        let count = self.shown.len();
        if count == 0 {
            return;
        }
        // Wrapping, so pressing the same letter walks through every
        // name that starts with it and comes back round.
        for step in 0..count {
            let index = (from + step) % count;
            let starts = self.shown[index]
                .name
                .chars()
                .next()
                .map(|c| c.to_lowercase().next().unwrap_or(c) == letter)
                .unwrap_or(false);
            if starts {
                self.select_only(index);
                self.scroll_to(index);
                return;
            }
        }
    }

    fn prompt_key(&mut self, event: &KeyEvent) {
        let held = self.modifiers;
        match event.keysym {
            Keysym::Escape => {
                self.prompt = None;
            }
            Keysym::Return | Keysym::KP_Enter => {
                if let Some((_, typed)) = self.prompt.take() {
                    self.connect(&typed);
                }
            }
            Keysym::BackSpace => {
                if let Some((_, typed)) = &mut self.prompt {
                    typed.pop();
                }
            }
            _ => {
                if held.ctrl || held.alt || held.logo {
                    return;
                }
                let Some(text) = &event.utf8 else { return };
                if let Some((_, typed)) = &mut self.prompt {
                    for ch in text.chars() {
                        if !ch.is_control() && typed.chars().count() < 300 {
                            typed.push(ch);
                        }
                    }
                }
            }
        }
    }

    fn rename_key(&mut self, event: &KeyEvent) {
        let held = self.modifiers;
        match event.keysym {
            Keysym::Escape => self.finish_rename(false),
            Keysym::Return | Keysym::KP_Enter => self.finish_rename(true),
            Keysym::BackSpace => {
                if let Some((_, text)) = &mut self.renaming {
                    text.pop();
                }
            }
            _ => {
                if held.ctrl || held.alt || held.logo {
                    return;
                }
                let Some(typed) = &event.utf8 else { return };
                if let Some((_, text)) = &mut self.renaming {
                    for ch in typed.chars() {
                        // A slash would move the file somewhere
                        // else, which Enter is not expected to do.
                        if !ch.is_control() && ch != '/' && text.chars().count() < 255 {
                            text.push(ch);
                        }
                    }
                }
            }
        }
    }

    /// Returns whether the key was taken by the search box.
    fn search_key(&mut self, event: &KeyEvent) -> bool {
        let held = self.modifiers;
        match event.keysym {
            Keysym::BackSpace => {
                self.filter.pop();
            }
            Keysym::Escape | Keysym::Return | Keysym::KP_Enter | Keysym::Down | Keysym::Up => {
                return false
            }
            _ => {
                if held.ctrl || held.alt || held.logo {
                    return false;
                }
                let Some(typed) = &event.utf8 else {
                    return false;
                };
                let mut any = false;
                for ch in typed.chars() {
                    if !ch.is_control() && self.filter.chars().count() < 120 {
                        self.filter.push(ch);
                        any = true;
                    }
                }
                if !any {
                    return false;
                }
            }
        }
        self.rearrange();
        self.selected.clear();
        self.scroll = 0;
        true
    }

    fn draw(&mut self, _qh: &QueueHandle<Self>) {
        if !self.configured {
            return;
        }
        let (width, height) = (self.width, self.height);
        let stride = width * 4;

        let buffer = match self.buffer.take() {
            Some(buffer) => buffer,
            None => match self
                .pool
                .create_buffer(width, height, stride, wl_shm::Format::Argb8888)
            {
                Ok((buffer, _)) => buffer,
                Err(error) => {
                    tracing::error!(%error, "could not get a buffer to draw into");
                    return;
                }
            },
        };

        // Everything the scene needs, worked out before the pool is
        // borrowed for the pixels.
        let layout = self.layout();
        let crumbs = history::crumbs(self.history.here());
        let here = self.here();
        let place_here = self.places.iter().position(|place| place.path == here);
        let palette = Palette::for_dark(true);
        // A drag in the air says what letting go would do, which
        // matters most when a modifier has changed it from a move
        // to a copy.
        let notice = match self.drag.as_ref().filter(|drag| {
            !matches!(drag.landing, ui::Landing::Nowhere | ui::Landing::Here)
        }) {
            Some(drag) => {
                let where_ = match &drag.landing {
                    ui::Landing::Item(index) => {
                        self.shown.get(*index).map(|entry| entry.name.clone())
                    }
                    ui::Landing::Place(index) => {
                        self.places.get(*index).map(|place| place.name.clone())
                    }
                    _ => None,
                };
                let action = ui::drop_action(
                    same_filesystem(drag.paths.first(), Path::new("/")),
                    self.modifiers.ctrl,
                    self.modifiers.shift,
                );
                where_.map(|name| {
                    let count = drag.paths.len();
                    let what = if count == 1 { "item" } else { "items" };
                    format!("{} {count} {what} to {name}", action.verb())
                })
            }
            None => None,
        }
        .or_else(|| self.notice.as_ref().map(|(text, _)| text.clone()));
        let menu = self.menu.clone();
        let prompt = self.prompt.clone();
        let dragging = self.drag.as_ref().and_then(|drag| {
            let first = drag
                .indices
                .first()
                .and_then(|index| self.shown.get(*index))
                .cloned()?;
            Some((drag.at, drag.indices.len(), first))
        });
        let (drop_item, drop_place) = match self.drag.as_ref().map(|drag| &drag.landing) {
            Some(ui::Landing::Item(index)) => (Some(*index), None),
            Some(ui::Landing::Place(index)) => (None, Some(*index)),
            _ => (None, None),
        };

        let mut buffer = buffer;
        let data = match self.pool.canvas(&buffer) {
            Some(data) => data,
            None => match self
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
            },
        };

        if let Some(mut canvas) = Canvas::new(data, width, height) {
            let scene = Scene {
                layout: &layout,
                places: &self.places,
                place_here,
                crumbs: &crumbs,
                entries: &self.shown,
                selected: &self.selected,
                hovered: self.hovered,
                hovered_button: self.hovered_button,
                order: self.order,
                show_hidden: self.show_hidden,
                filter: &self.filter,
                searching: self.searching,
                renaming: self.renaming.clone(),
                notice: notice.as_deref(),
                now: SystemTime::now(),
                band: self.band,
                can_back: self.history.can_go_back(),
                can_forward: self.history.can_go_forward(),
                can_up: self.history.parent().is_some(),
                menu: menu.as_ref().map(|(rect, lines, over)| (*rect, lines.as_slice(), *over)),
                prompt: prompt.as_ref().map(|(q, typed)| (q.as_str(), typed.as_str())),
                dragging: dragging.clone(),
                drop_item,
                drop_place,
            };
            let mut tools = paint::Tools {
                font: &mut self.font,
                bold: &mut self.bold,
                icons: &mut self.icons,
            };
            paint::draw(&mut canvas, &mut tools, &scene, palette);
        }

        let surface = self.window.wl_surface();
        surface.damage_buffer(0, 0, width, height);
        if let Err(error) = buffer.attach_to(surface) {
            tracing::error!(%error, "could not attach the buffer");
        }
        surface.commit();
        self.buffer = Some(buffer);
        self.dirty = false;
    }
}

/// Whether two paths are on the same filesystem.
///
/// Compared by device number, which is what decides whether a move
/// is a rename or a copy-and-delete. Where it cannot be told — a
/// path that is not there yet, a platform without the field — the
/// answer is "yes", because a move is what a drag means by default
/// and the operation itself falls back correctly either way.
#[cfg(unix)]
fn same_filesystem(one: Option<&PathBuf>, other: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Some(one) = one else { return true };
    let device = |path: &Path| std::fs::metadata(path).ok().map(|meta| meta.dev());
    match (device(one), device(other)) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    }
}

#[cfg(not(unix))]
fn same_filesystem(_one: Option<&PathBuf>, _other: &Path) -> bool {
    true
}

/// Run a program and say whether it worked.
///
/// `Err` means it is not installed, which is worth saying
/// differently from "it ran and failed".
fn run(program: &str, args: &[String], at: Option<&Path>) -> std::io::Result<bool> {
    let mut command = std::process::Command::new(program);
    command
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if let Some(at) = at {
        command.current_dir(at);
    }
    Ok(command.status()?.success())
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
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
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
        _: &QueueHandle<Self>,
        _: &Window,
        configure: WindowConfigure,
        _: u32,
    ) {
        let (width, height) = configure.new_size;
        self.width = width
            .map(|w| w.get() as i32)
            .unwrap_or(self.width)
            .max(ui::MIN_WIDTH);
        self.height = height
            .map(|h| h.get() as i32)
            .unwrap_or(self.height)
            .max(ui::MIN_HEIGHT);
        // The old buffer is the wrong size now; keeping it would
        // draw the previous frame stretched.
        self.buffer = None;
        self.configured = true;
        self.dirty = true;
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
        self.on_key(&event);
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

    /// A held key repeats, which is what makes arrow navigation and
    /// backspace in a name feel like a text field rather than a
    /// series of taps.
    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.on_key(&event);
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
            let at = (event.position.0 as i32, event.position.1 as i32);
            match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    self.pointer_at = Some(at);
                    self.on_motion(at);
                }
                PointerEventKind::Leave { .. } => {
                    self.pointer_at = None;
                    if self.hovered.is_some() || self.hovered_button.is_some() {
                        self.hovered = None;
                        self.hovered_button = None;
                        self.dirty = true;
                    }
                }
                PointerEventKind::Press { button, .. } => {
                    // 272 is the left button and 273 the right, as
                    // Linux numbers them.
                    if button == 272 {
                        self.pressed_at = Some(at);
                    }
                    self.on_click(at, button == 273);
                }
                PointerEventKind::Release { button, .. } => {
                    if button == 272 {
                        self.pressed_at = None;
                        if self.drag.is_some() {
                            self.finish_drag();
                        }
                        if self.band.take().is_some() {
                            self.dirty = true;
                        }
                    }
                }
                PointerEventKind::Axis {
                    vertical,
                    horizontal,
                    ..
                } => {
                    let mut by = vertical.absolute;
                    if by == 0.0 && vertical.discrete != 0 {
                        by = vertical.discrete as f64 * 48.0;
                    }
                    if by == 0.0 {
                        // A horizontal wheel still scrolls the
                        // list, since there is nothing to scroll
                        // sideways.
                        by = horizontal.absolute;
                    }
                    if by != 0.0 {
                        let layout = self.layout();
                        let was = self.scroll;
                        self.scroll =
                            (self.scroll + by.round() as i32).clamp(0, layout.furthest());
                        if self.scroll != was {
                            self.dirty = true;
                            if let Some(at) = self.pointer_at {
                                self.on_motion(at);
                            }
                        }
                    }
                }
            }
        }
    }
}

impl App {
    fn on_motion(&mut self, at: (i32, i32)) {
        // A line of the open menu lights up under the pointer.
        if let Some((menu, lines, over)) = &self.menu {
            let now = ui::menu_rows(*menu, lines)
                .iter()
                .zip(lines)
                .position(|(row, line)| line.is_some() && row.contains(at.0, at.1));
            if *over != now {
                let (rect, lines) = (*menu, lines.clone());
                self.menu = Some((rect, lines, now));
                self.dirty = true;
            }
            return;
        }
        let layout = self.layout();
        // A drag of files in hand follows the pointer.
        if self.drag.is_some() {
            let dragged: Vec<usize> =
                self.drag.as_ref().map(|d| d.indices.clone()).unwrap_or_default();
            let shown = &self.shown;
            let landing = ui::landing(&layout, at, &dragged, &|index| {
                shown.get(index).map(|entry| entry.is_dir).unwrap_or(false)
            });
            if let Some(drag) = &mut self.drag {
                drag.at = at;
                drag.landing = landing;
            }
            self.dirty = true;
            return;
        }

        // A press that began on a selected file, moved far enough:
        // that is a drag of those files, not a rubber band.
        if let Some(from) = self.pressed_at {
            if ui::far_enough(from, at) {
                if let Some(Hit::Item(index)) = ui::hit(&layout, from) {
                    // Dragging an unselected file drags that one;
                    // dragging a selected one drags the lot, which
                    // is what makes a multiple selection useful.
                    let indices: Vec<usize> = if self.selected.contains(&index) {
                        let mut all = self.selected.clone();
                        all.sort_unstable();
                        all
                    } else {
                        self.select_only(index);
                        vec![index]
                    };
                    let paths: Vec<PathBuf> = indices
                        .iter()
                        .filter_map(|i| self.shown.get(*i))
                        .map(|entry| entry.path.clone())
                        .collect();
                    if !paths.is_empty() {
                        self.drag = Some(Drag {
                            indices,
                            paths,
                            at,
                            landing: ui::Landing::Nowhere,
                        });
                        self.dirty = true;
                        return;
                    }
                }
            }
        }

        // A drag from empty space draws a rubber band.
        if let Some(from) = self.pressed_at {
            let far = (from.0 - at.0).abs() > 3 || (from.1 - at.1).abs() > 3;
            let started_empty = matches!(ui::hit(&layout, from), Some(Hit::Background))
                && layout.content.contains(from.0, from.1);
            if far && started_empty {
                let band = Rect::new(
                    from.0.min(at.0),
                    from.1.min(at.1),
                    (from.0 - at.0).abs(),
                    (from.1 - at.1).abs(),
                );
                self.band = Some((band, self.modifiers.ctrl));
                self.selected = ui::band(&layout, from, at);
                self.dirty = true;
                return;
            }
        }

        let (item, button) = match ui::hit(&layout, at) {
            Some(Hit::Item(index)) => (Some(index), None),
            Some(Hit::Button(button)) => (None, Some(button)),
            _ => (None, None),
        };
        if item != self.hovered || button != self.hovered_button {
            self.hovered = item;
            self.hovered_button = button;
            self.dirty = true;
        }
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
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
