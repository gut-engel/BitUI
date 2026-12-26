//! Every application installed on the machine, and its icon.
//!
//! The index is read from `.desktop` files, which is where the information
//! actually lives: the freedesktop Desktop Entry spec is what every Linux
//! application already ships, and a desktop that kept its own list would be
//! a desktop that disagrees with the package manager by Tuesday.
//!
//! Icons come from the icon theme, decoded here rather than themed by a
//! toolkit: PNG for hicolor's fixed sizes, SVG for everything modern. An
//! application with no icon anywhere gets a lettered tile, which is what the
//! Dock has always drawn for a window it has no icon for.
//!
//! # What this deliberately does not do
//!
//! It does not watch the directories. A desktop that re-reads a thousand
//! files whenever anything changes under `/usr/share` is a desktop that
//! stutters during a system update; the index is read when the launcher is
//! first opened and refreshed when it is opened again after a minute.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long an index stays fresh before opening the launcher re-reads it.
const FRESH: Duration = Duration::from_secs(60);

/// One installed application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// What to show: `Name`, or the file's own stem if it has none.
    pub name: String,
    /// `Icon`: a theme icon name, or an absolute path.
    pub icon: Option<String>,
    /// `Exec`, with the field codes taken out.
    pub command: String,
    /// Whether it wants a terminal of its own.
    pub terminal: bool,
    /// The id other things know it by: the file stem, which is also what
    /// most toolkits report as the Wayland app id.
    pub id: String,
    /// `StartupWMClass`: what the application calls its windows when that
    /// is not the same as its file name. Half of X11-era applications, and
    /// most Electron ones, need this to be matched to their own windows.
    pub wm_class: Option<String>,
}

/// The applications on this machine, newest read first.
#[derive(Debug, Default)]
pub struct Apps {
    pub entries: Vec<App>,
    read_at: Option<Instant>,
}

impl Apps {
    /// Read the index if it has never been read, or if it is stale.
    pub fn refresh(&mut self, now: Instant) {
        if self
            .read_at
            .is_some_and(|read| now.saturating_duration_since(read) < FRESH)
        {
            return;
        }
        self.read_at = Some(now);
        self.entries = read_all();
        tracing::info!(count = self.entries.len(), "applications indexed");
    }

    /// The icon name for a window's Wayland app id, if any application on
    /// the machine claims it.
    ///
    /// Three ways, in the order they are worth trusting: the application
    /// says so itself with `StartupWMClass`; the id is the `.desktop`
    /// file's own name; or the last part of a reverse-domain id matches,
    /// which is how `org.kde.konsole` finds `konsole`. Case is ignored
    /// throughout, because toolkits disagree about it.
    pub fn icon_for_window(&self, app_id: &str) -> Option<&str> {
        let wanted = app_id.to_lowercase();
        let tail = wanted.rsplit('.').next().unwrap_or(&wanted).to_owned();
        let matches = |app: &&App| {
            app.wm_class
                .as_deref()
                .is_some_and(|class| class.eq_ignore_ascii_case(app_id))
                || app.id.eq_ignore_ascii_case(app_id)
                || app.id.to_lowercase().rsplit('.').next() == Some(tail.as_str())
        };
        self.entries
            .iter()
            .find(matches)
            .and_then(|app| app.icon.as_deref())
    }

    /// The entries whose name contains `query`, case ignored. An empty
    /// query is everything.
    pub fn matching(&self, query: &str) -> Vec<&App> {
        let query = query.trim().to_lowercase();
        self.entries
            .iter()
            .filter(|app| query.is_empty() || app.name.to_lowercase().contains(&query))
            .collect()
    }
}

/// Where `.desktop` files live, in the order the spec gives them: the user's
/// own first, so a local override wins.
fn application_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("XDG_DATA_HOME") {
        dirs.push(PathBuf::from(home).join("applications"));
    } else if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share/applications"));
    }
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_owned());
    for dir in data_dirs.split(':').filter(|dir| !dir.is_empty()) {
        dirs.push(PathBuf::from(dir).join("applications"));
    }
    dirs
}

fn read_all() -> Vec<App> {
    let mut seen: HashMap<String, App> = HashMap::new();
    for dir in application_dirs() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.filter_map(|entry| entry.ok()) {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            // The first directory to offer an id keeps it: that is the
            // user's own copy overriding the system one.
            if seen.contains_key(id) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            if let Some(app) = parse(&text, id) {
                seen.insert(id.to_owned(), app);
            }
        }
    }
    let mut apps: Vec<App> = seen.into_values().collect();
    // Sorted by name, case-insensitively: a grid of applications in
    // directory order is a grid nobody can find anything in.
    apps.sort_by_key(|app| app.name.to_lowercase());
    apps
}

/// Read one `.desktop` file. `None` for anything that is not an application
/// a person can start, which is most of what is in those directories: link
/// entries, settings panels, and everything marked `NoDisplay`.
pub fn parse(text: &str, id: &str) -> Option<App> {
    let mut in_entry = false;
    let mut name = None;
    let mut icon = None;
    let mut exec = None;
    let mut terminal = false;
    let mut hidden = false;
    let mut kind = None;
    let mut wm_class = None;

    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            // Only the main group: an action group has its own Name and
            // Exec, and taking those would launch the wrong thing.
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match key {
            // The plain key only: a localised `Name[de]` is somebody else's
            // language until BitUI has one of its own.
            "Name" => name = Some(value.to_owned()),
            "Icon" => icon = Some(value.to_owned()),
            "Exec" => exec = Some(value.to_owned()),
            "Type" => kind = Some(value.to_owned()),
            "Terminal" => terminal = value == "true",
            "StartupWMClass" => wm_class = Some(value.to_owned()),
            "NoDisplay" | "Hidden" => hidden |= value == "true",
            _ => {}
        }
    }

    if hidden || kind.as_deref() != Some("Application") {
        return None;
    }
    let command = strip_field_codes(&exec?);
    if command.is_empty() {
        return None;
    }
    Some(App {
        name: name.unwrap_or_else(|| id.to_owned()),
        icon: icon.filter(|icon| !icon.is_empty()),
        command,
        terminal,
        id: id.to_owned(),
        wm_class,
    })
}

/// Take the `%f`, `%U`, `%i`… out of an `Exec` line.
///
/// They are placeholders for files and URLs the launcher is passing in, and
/// BitUI passes none: an application started with a literal `%U` on its
/// command line opens a file called "%U", or refuses to start.
pub fn strip_field_codes(exec: &str) -> String {
    let mut out = String::with_capacity(exec.len());
    let mut chars = exec.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            // %% is a literal per cent.
            Some('%') => out.push('%'),
            // Every other code takes its argument with it.
            Some(_) => {}
            None => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

// --- icons ----------------------------------------------------------------

/// A decoded icon: straight RGBA, ready to be composited.
#[derive(Debug, Clone, PartialEq)]
pub struct Icon {
    pub size: i32,
    /// `size * size` pixels, RGBA8888, not premultiplied.
    pub pixels: Vec<u8>,
    /// How much of the square the artwork actually covers, 0 to 1.
    ///
    /// Decides how the icon is drawn. Artwork that fills its square is an
    /// application icon already and is simply cut to the Dock's shape.
    /// A sparse one is a glyph — most of the icons on a Linux desktop are
    /// — and gets a plate behind it, because a bare symbol floating in the
    /// Dock next to full-bleed icons looks like a mistake.
    pub coverage: f32,
    /// The artwork's own average colour, which is what the plate behind a
    /// sparse glyph is tinted with, so the result still looks like that
    /// application rather than like a grey box.
    pub tint: (u8, u8, u8),
}

/// Measure how much of the square an icon covers, and its average colour.
///
/// Coverage is the mean alpha rather than the fraction of non-transparent
/// pixels: a large soft shadow should not count as "fills the square".
pub fn survey(pixels: &[u8]) -> (f32, (u8, u8, u8)) {
    let mut alpha_total: u64 = 0;
    let mut sums = [0u64; 3];
    let count = (pixels.len() / 4).max(1);
    for pixel in pixels.chunks_exact(4) {
        let alpha = pixel[3] as u64;
        alpha_total += alpha;
        for channel in 0..3 {
            sums[channel] += pixel[channel] as u64 * alpha;
        }
    }
    let weight = alpha_total.max(1);
    let tint = (
        (sums[0] / weight) as u8,
        (sums[1] / weight) as u8,
        (sums[2] / weight) as u8,
    );
    (alpha_total as f32 / (count as f32 * 255.0), tint)
}

/// Above this, the artwork is treated as a finished application icon and
/// only cut to shape. Below it, a plate is drawn behind it.
///
/// A real app icon reaches its own edges, so it measures near 1. A glyph
/// on transparency — a cog, an envelope — rarely passes a half.
pub const FILLS_THE_SQUARE: f32 = 0.82;

/// Icons, decoded once and kept.
#[derive(Debug, Default)]
pub struct IconCache {
    icons: HashMap<(String, i32), Option<Icon>>,
}

impl IconCache {
    /// The icon for this name at this size, decoding it if it is new.
    ///
    /// `None` means there is nothing to draw and the caller should fall back
    /// to a lettered tile — a missing icon is not an error, it is a fact
    /// about the application.
    pub fn get(&mut self, name: &str, size: i32) -> Option<&Icon> {
        let key = (name.to_owned(), size);
        if !self.icons.contains_key(&key) {
            let icon = find_icon(name, size).and_then(|path| decode(&path, size));
            if icon.is_none() {
                tracing::debug!(name, "no icon found");
            }
            self.icons.insert(key.clone(), icon);
        }
        self.icons.get(&key).and_then(|icon| icon.as_ref())
    }

    /// Forget everything. The launcher does this when it closes: a hundred
    /// decoded icons is a megabyte that nothing is looking at.
    pub fn clear(&mut self) {
        self.icons.clear();
    }

    /// How many icons are decoded and resident. Read by the memory check.
    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.icons.len()
    }
}

/// Where icon themes live.
fn icon_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(&home).join(".local/share/icons"));
        dirs.push(PathBuf::from(home).join(".icons"));
    }
    for dir in std::env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_owned())
        .split(':')
        .filter(|dir| !dir.is_empty())
    {
        dirs.push(PathBuf::from(dir).join("icons"));
    }
    dirs.push(PathBuf::from("/usr/share/pixmaps"));
    dirs
}

/// Themes to look in, in order.
///
/// Whatever the session says it is using first, then the two that are on
/// nearly every machine, then `hicolor`, which the spec requires every
/// application to install into and is therefore the backstop.
fn icon_themes() -> Vec<String> {
    let mut themes: Vec<String> = Vec::new();
    if let Ok(theme) = std::env::var("BITUI_ICON_THEME") {
        themes.push(theme);
    }
    for theme in ["Papirus", "Adwaita", "breeze", "gnome", "hicolor"] {
        themes.push(theme.to_owned());
    }
    themes
}

/// Find a file for an icon name.
///
/// An `Icon` that is an absolute path is used as it stands; otherwise every
/// theme is searched for the name at a size close to the one asked for,
/// largest first — scaling a big icon down looks far better than scaling a
/// small one up.
pub fn find_icon(name: &str, size: i32) -> Option<PathBuf> {
    let direct = Path::new(name);
    if direct.is_absolute() && direct.exists() {
        return Some(direct.to_path_buf());
    }

    // The sizes themes actually use, from the most useful one down.
    let mut sizes: Vec<String> = Vec::new();
    for candidate in [512, 256, 128, 96, 64, 48, 32, 24, 22, 16] {
        if candidate >= size {
            sizes.push(candidate.to_string());
        }
    }
    sizes.push("scalable".to_owned());
    sizes.push("symbolic".to_owned());
    for candidate in [48, 32, 24, 16] {
        sizes.push(candidate.to_string());
    }

    for root in icon_dirs() {
        // /usr/share/pixmaps has no theme or size structure at all.
        for extension in ["png", "svg", "xpm"] {
            let flat = root.join(format!("{name}.{extension}"));
            if flat.is_file() {
                return Some(flat);
            }
        }
        for theme in icon_themes() {
            let theme_dir = root.join(&theme);
            if !theme_dir.is_dir() {
                continue;
            }
            for size_dir in &sizes {
                for shape in [
                    format!("{size_dir}x{size_dir}/apps"),
                    format!("{size_dir}/apps"),
                    format!("apps/{size_dir}"),
                    format!("{size_dir}x{size_dir}@2x/apps"),
                ] {
                    for extension in ["png", "svg"] {
                        let path = theme_dir.join(&shape).join(format!("{name}.{extension}"));
                        if path.is_file() {
                            return Some(path);
                        }
                    }
                }
            }
        }
    }
    None
}

/// Decode an icon file to RGBA at `size`.
pub fn decode(path: &Path, size: i32) -> Option<Icon> {
    match path.extension().and_then(|e| e.to_str()) {
        Some("svg") => decode_svg(path, size),
        Some("png") => decode_png(path, size),
        _ => None,
    }
}

fn decode_png(path: &Path, size: i32) -> Option<Icon> {
    let file = std::fs::File::open(path).ok()?;
    let decoder = png::Decoder::new(std::io::BufReader::new(file));
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    let (width, height) = (info.width as i32, info.height as i32);

    // Everything is brought to RGBA8: themes ship greyscale, palettes and
    // RGB alike, and the rest of this module only knows one layout.
    let channels = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Grayscale => 1,
        png::ColorType::Indexed => return None,
    };
    if info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    for (index, pixel) in buffer
        .chunks_exact(channels)
        .take((width * height) as usize)
        .enumerate()
    {
        let out = &mut rgba[index * 4..index * 4 + 4];
        match channels {
            4 => out.copy_from_slice(pixel),
            3 => {
                out[..3].copy_from_slice(pixel);
                out[3] = 255;
            }
            2 => {
                out[0] = pixel[0];
                out[1] = pixel[0];
                out[2] = pixel[0];
                out[3] = pixel[1];
            }
            _ => {
                out[0] = pixel[0];
                out[1] = pixel[0];
                out[2] = pixel[0];
                out[3] = 255;
            }
        }
    }
    Some(scale(&rgba, width, height, size))
}

fn decode_svg(path: &Path, size: i32) -> Option<Icon> {
    let data = std::fs::read(path).ok()?;
    let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size as u32, size as u32)?;
    let tree_size = tree.size();
    let scale = (size as f32 / tree_size.width()).min(size as f32 / tree_size.height());
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(
        (size as f32 - tree_size.width() * scale) / 2.0,
        (size as f32 - tree_size.height() * scale) / 2.0,
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    // tiny-skia gives premultiplied RGBA; this module works in straight.
    let mut pixels = pixmap.take();
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = pixel[3];
        if alpha != 0 && alpha != 255 {
            for channel in &mut pixel[..3] {
                *channel = ((*channel as u32 * 255) / alpha as u32).min(255) as u8;
            }
        }
    }
    let (coverage, tint) = survey(&pixels);
    Some(Icon {
        size,
        pixels,
        coverage,
        tint,
    })
}

/// Resample a square RGBA image to another square size.
///
/// Used to inset a sparse glyph inside its plate. Shares [`scale`]'s
/// box-sampling, and returns the pixels rather than an [`Icon`] because
/// the caller is drawing, not caching.
pub fn resample(pixels: &[u8], from: i32, to: i32) -> Vec<u8> {
    if from <= 0 || to <= 0 || pixels.len() < (from * from * 4) as usize {
        return Vec::new();
    }
    scale(pixels, from, from, to).pixels
}

/// Box-sample an RGBA image to a square of `size`.
///
/// Box rather than bilinear because icons are mostly being made *smaller*,
/// and averaging the pixels that fall into each output cell is both sharper
/// and cheaper than sampling four of them.
fn scale(rgba: &[u8], width: i32, height: i32, size: i32) -> Icon {
    if width == size && height == size {
        let (coverage, tint) = survey(rgba);
        return Icon {
            size,
            pixels: rgba.to_vec(),
            coverage,
            tint,
        };
    }
    let mut out = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        let y0 = (y * height / size).clamp(0, height - 1);
        let y1 = (((y + 1) * height + size - 1) / size).clamp(y0 + 1, height);
        for x in 0..size {
            let x0 = (x * width / size).clamp(0, width - 1);
            let x1 = (((x + 1) * width + size - 1) / size).clamp(x0 + 1, width);
            let mut sums = [0u32; 4];
            let mut count = 0u32;
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let pixel = &rgba[((sy * width + sx) * 4) as usize..][..4];
                    // Weighted by alpha, so that the colour of a
                    // transparent pixel does not bleed into its neighbours.
                    let alpha = pixel[3] as u32;
                    sums[0] += pixel[0] as u32 * alpha;
                    sums[1] += pixel[1] as u32 * alpha;
                    sums[2] += pixel[2] as u32 * alpha;
                    sums[3] += alpha;
                    count += 1;
                }
            }
            let index = ((y * size + x) * 4) as usize;
            let alpha_total = sums[3].max(1);
            out[index] = (sums[0] / alpha_total) as u8;
            out[index + 1] = (sums[1] / alpha_total) as u8;
            out[index + 2] = (sums[2] / alpha_total) as u8;
            out[index + 3] = (sums[3] / count.max(1)) as u8;
        }
    }
    let (coverage, tint) = survey(&out);
    Icon {
        size,
        pixels: out,
        coverage,
        tint,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GHOSTTY: &str = "\
[Desktop Entry]
Type=Application
Name=Ghostty
Icon=com.mitchellh.ghostty
Exec=ghostty %U
Terminal=false
Categories=System;TerminalEmulator;

[Desktop Action new-window]
Name=New Window
Exec=ghostty --new-window
";

    #[test]
    fn an_application_is_read_out_of_its_desktop_file() {
        let app = parse(GHOSTTY, "com.mitchellh.ghostty").unwrap();
        assert_eq!(app.name, "Ghostty");
        assert_eq!(app.icon.as_deref(), Some("com.mitchellh.ghostty"));
        assert_eq!(
            app.command, "ghostty",
            "the field codes have to go, or it opens a file called %U"
        );
        assert!(!app.terminal);
    }

    #[test]
    fn an_actions_own_name_is_not_the_applications() {
        // The group after [Desktop Entry] has a Name and an Exec of its
        // own; reading those would put "New Window" in the launcher.
        let app = parse(GHOSTTY, "ghostty").unwrap();
        assert_eq!(app.name, "Ghostty");
        assert_eq!(app.command, "ghostty");
    }

    #[test]
    fn things_that_are_not_applications_are_left_out() {
        let hidden = "[Desktop Entry]\nType=Application\nName=X\nExec=x\nNoDisplay=true\n";
        assert_eq!(parse(hidden, "x"), None);
        let link = "[Desktop Entry]\nType=Link\nName=X\nURL=https://example.com\n";
        assert_eq!(parse(link, "x"), None);
        let nothing_to_run = "[Desktop Entry]\nType=Application\nName=X\n";
        assert_eq!(parse(nothing_to_run, "x"), None);
    }

    #[test]
    fn an_entry_with_no_name_falls_back_to_its_file_name() {
        let app = parse("[Desktop Entry]\nType=Application\nExec=thing\n", "org.thing").unwrap();
        assert_eq!(app.name, "org.thing");
    }

    #[test]
    fn field_codes_go_and_everything_else_stays() {
        assert_eq!(strip_field_codes("firefox %u"), "firefox");
        assert_eq!(strip_field_codes("env FOO=1 app -f %F --x"), "env FOO=1 app -f --x");
        assert_eq!(strip_field_codes("app --rate 100%%"), "app --rate 100%");
        assert_eq!(strip_field_codes("app"), "app");
    }

    #[test]
    fn a_window_finds_the_application_it_belongs_to() {
        let entries = vec![
            App {
                name: "Konsole".into(),
                icon: Some("utilities-terminal".into()),
                command: "konsole".into(),
                terminal: false,
                id: "org.kde.konsole".into(),
                wm_class: None,
            },
            App {
                name: "Spotify".into(),
                icon: Some("spotify".into()),
                command: "spotify".into(),
                terminal: false,
                id: "spotify".into(),
                wm_class: Some("Spotify".into()),
            },
        ];
        let apps = Apps {
            entries,
            ..Default::default()
        };
        // The window's own id, whatever case it arrives in.
        assert_eq!(apps.icon_for_window("org.kde.konsole"), Some("utilities-terminal"));
        assert_eq!(apps.icon_for_window("org.kde.Konsole"), Some("utilities-terminal"));
        // The tail of a reverse-domain id against a plain file name.
        assert_eq!(apps.icon_for_window("com.spotify.Client"), None);
        // ...and what the application says it calls its own windows.
        assert_eq!(apps.icon_for_window("Spotify"), Some("spotify"));
        assert_eq!(apps.icon_for_window("nothing-at-all"), None);
    }

    #[test]
    fn the_index_is_sorted_by_name_and_searchable() {
        let entries = vec![
            App {
                name: "Zed".into(),
                icon: None,
                command: "zed".into(),
                terminal: false,
                id: "zed".into(),
                wm_class: None,
            },
            App {
                name: "aerc".into(),
                icon: None,
                command: "aerc".into(),
                terminal: true,
                id: "aerc".into(),
                wm_class: None,
            },
        ];
        let mut apps = Apps {
            entries,
            ..Default::default()
        };
        apps.entries.sort_by_key(|app| app.name.to_lowercase());
        assert_eq!(apps.entries[0].name, "aerc");
        assert_eq!(apps.matching("ze").len(), 1);
        assert_eq!(apps.matching("").len(), 2);
        assert_eq!(apps.matching("nothing").len(), 0);
    }

    #[test]
    fn scaling_keeps_the_picture_and_the_transparency() {
        // A 4x4 icon: opaque red on the left, transparent on the right.
        let mut rgba = Vec::new();
        for _ in 0..4 {
            for x in 0..4 {
                let opaque = x < 2;
                rgba.extend_from_slice(&[255, 0, 0, if opaque { 255 } else { 0 }]);
            }
        }
        let icon = scale(&rgba, 4, 4, 2);
        assert_eq!(icon.size, 2);
        assert_eq!(icon.pixels.len(), 2 * 2 * 4);
        assert_eq!(icon.pixels[3], 255, "the opaque half must stay opaque");
        assert_eq!(icon.pixels[7], 0, "the clear half must stay clear");
        assert_eq!(icon.pixels[0], 255, "and the colour must survive");
    }

    #[test]
    fn an_icon_that_is_already_the_right_size_is_not_touched() {
        let rgba = vec![7u8; 2 * 2 * 4];
        assert_eq!(scale(&rgba, 2, 2, 2).pixels, rgba);
    }
}

#[cfg(test)]
mod shipped_entries {
    use super::*;

    /// The desktop entries BitUI installs for its own applications.
    ///
    /// Read from the source tree and put through the same parser
    /// the launcher uses. Without entries that this accepts, BitUI's
    /// own programs are the only ones on the machine that cannot be
    /// started from the launcher — and nothing else in the test
    /// suite would notice, because the parser would simply return
    /// `None` and the Dock would show one fewer tile.
    fn shipped() -> Vec<(String, String)> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("the workspace root")
            .join("data/applications");
        let mut found = Vec::new();
        let Ok(entries) = std::fs::read_dir(&root) else {
            return found;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let id = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default()
                .to_owned();
            if let Ok(text) = std::fs::read_to_string(&path) {
                found.push((id, text));
            }
        }
        found.sort();
        found
    }

    #[test]
    fn every_entry_bitui_ships_is_one_the_launcher_can_read() {
        let shipped = shipped();
        assert_eq!(
            shipped.len(),
            3,
            "expected Settings, Terminal and Files; found {:?}",
            shipped.iter().map(|(id, _)| id).collect::<Vec<_>>()
        );
        for (id, text) in &shipped {
            let app = parse(text, id).unwrap_or_else(|| panic!("{id} did not parse"));
            assert!(!app.name.is_empty(), "{id} has no name");
            assert!(!app.command.is_empty(), "{id} has no command");
            // Named without a path, so it is found on PATH wherever
            // the person installed it.
            assert!(
                !app.command.starts_with('/'),
                "{id} names an absolute path: {}",
                app.command
            );
            assert!(
                app.command.starts_with("bitui-"),
                "{id} runs {:?}, which is not one of BitUI's",
                app.command
            );
            // An icon from the theme, so it looks like the rest of
            // the desktop rather than like the one application that
            // ignored your icon pack.
            let icon = app.icon.as_deref().unwrap_or_default();
            assert!(!icon.is_empty(), "{id} has no icon");
            assert!(
                !icon.starts_with('/'),
                "{id} points at a file instead of naming a theme icon: {icon}"
            );
            // And the window it opens has to be matched back to it,
            // or the Dock draws a second tile beside the first.
            assert_eq!(
                app.wm_class.as_deref(),
                Some(id.as_str()),
                "{id}'s StartupWMClass does not match its own id"
            );
            assert!(!app.terminal, "{id} should not ask for a terminal");
        }
    }

    /// The app ids the entries claim must be the ones the windows
    /// actually report, or the Dock cannot match them.
    #[test]
    fn the_entries_name_the_app_ids_the_programs_really_use() {
        let ids: Vec<String> = shipped().into_iter().map(|(id, _)| id).collect();
        for wanted in ["org.bitui.Settings", "org.bitui.Terminal", "org.bitui.Files"] {
            assert!(ids.iter().any(|id| id == wanted), "{wanted} is not shipped");
        }
    }

    /// Field codes are taken out before the command is run.
    #[test]
    fn the_file_managers_field_code_does_not_reach_the_command_line() {
        let (_, text) = shipped()
            .into_iter()
            .find(|(id, _)| id == "org.bitui.Files")
            .expect("the Files entry");
        let app = parse(&text, "org.bitui.Files").expect("it parses");
        // `%f` is for the launcher to fill in, not something to
        // hand to the program as a literal argument.
        assert_eq!(app.command, "bitui-files");
    }
}
