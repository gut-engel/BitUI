//! The lock screen.
//!
//! # Why the compositor draws it, when BitUI's rule is that it should not
//!
//! BitUI puts its own windows in their own processes — the terminal, the
//! login screen, Settings. The lock screen is the exception, and for one
//! reason: a lock screen drawn by a client is only as reliable as that
//! client. If it crashes, the compositor must decide what to do with an
//! unlocked session and a dead locker, and every answer to that question
//! is worse than not asking it. Drawn here, there is nothing to crash
//! separately — if the compositor dies the session goes with it, which
//! is the safe direction.
//!
//! # The rule
//!
//! **Never lock a screen that cannot be unlocked.** [`auth::available`]
//! is checked before locking and locking is refused if it fails, because
//! a lock screen that cannot authenticate is a reboot with extra steps.
//!
//! The password is held here and nowhere else. The painter is given a
//! count of characters, never the characters.

pub mod auth;
pub mod paint;

use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

/// How long the lock takes to fade in, and to fade out again.
pub const FADE: Duration = Duration::from_millis(260);
/// How long the "wrong password" shake lasts.
const SHAKE: Duration = Duration::from_millis(420);
/// How far it moves, at its widest.
const SHAKE_DISTANCE: f32 = 9.0;

/// What a finished authentication attempt says.
pub struct Verdict {
    pub accepted: bool,
}

/// The state of a locked screen.
pub struct Lock {
    /// Who must type their password.
    pub user: String,
    pub display_name: String,
    /// Held here and given to no one else.
    password: String,
    /// When the screen locked, for the fade in.
    locked_at: Instant,
    /// Set when unlocking, for the fade out. The lock is dropped once
    /// this has run its course.
    unlocking_at: Option<Instant>,
    /// When the last attempt was refused, for the shake.
    refused_at: Option<Instant>,
    /// How many attempts have been refused, so the caption can say so.
    pub attempts: u32,
    /// Whether PAM is currently being asked.
    pub busy: bool,
    /// Results coming back from the worker thread.
    results: Receiver<Verdict>,
    sender: Sender<Verdict>,
}

impl Lock {
    /// Lock the screen, or refuse to.
    ///
    /// `None` when there is no way to authenticate: see the module
    /// documentation. The caller must tell the user, not pretend it
    /// worked.
    pub fn new() -> Option<Self> {
        if !auth::available() {
            tracing::error!(
                "refusing to lock: no PAM service is installed, so the \
                 screen could not be unlocked again. Install /etc/pam.d/bitui."
            );
            return None;
        }
        let user = auth::current_user()?;
        let display_name = display_name_for(&user).unwrap_or_else(|| user.clone());
        let (sender, results) = std::sync::mpsc::channel();
        Some(Self {
            user,
            display_name,
            password: String::new(),
            locked_at: Instant::now(),
            unlocking_at: None,
            refused_at: None,
            attempts: 0,
            busy: false,
            results,
            sender,
        })
    }

    /// How far into the lock animation, 0 to 1. Counts back down again
    /// while unlocking.
    pub fn reveal(&self, now: Instant) -> f32 {
        if let Some(started) = self.unlocking_at {
            let gone = now.saturating_duration_since(started).as_secs_f32()
                / FADE.as_secs_f32();
            return ease((1.0 - gone).clamp(0.0, 1.0));
        }
        let through =
            now.saturating_duration_since(self.locked_at).as_secs_f32() / FADE.as_secs_f32();
        ease(through.clamp(0.0, 1.0))
    }

    /// How far sideways the card is, for the refusal shake.
    ///
    /// A damped sine: three passes that get smaller, rather than a
    /// single lurch. It says "no" without being a cartoon.
    pub fn shake(&self, now: Instant) -> f32 {
        let Some(refused) = self.refused_at else {
            return 0.0;
        };
        let through = now.saturating_duration_since(refused).as_secs_f32() / SHAKE.as_secs_f32();
        if through >= 1.0 {
            return 0.0;
        }
        let decay = 1.0 - through;
        (through * std::f32::consts::PI * 6.0).sin() * SHAKE_DISTANCE * decay * decay
    }

    /// Whether the lock is on its way out and should be dropped.
    pub fn finished(&self, now: Instant) -> bool {
        self.unlocking_at
            .is_some_and(|started| now.saturating_duration_since(started) >= FADE)
    }

    /// Whether anything is still moving, so the frame must be redrawn.
    pub fn animating(&self, now: Instant) -> bool {
        self.busy
            || self.unlocking_at.is_some()
            || now.saturating_duration_since(self.locked_at) < FADE
            || self
                .refused_at
                .is_some_and(|refused| now.saturating_duration_since(refused) < SHAKE)
    }

    pub fn typed(&self) -> usize {
        self.password.chars().count()
    }

    /// What to say under the field.
    pub fn caption(&self) -> (String, bool) {
        if self.busy {
            return ("Checking…".to_owned(), false);
        }
        match self.attempts {
            0 => ("Enter your password".to_owned(), false),
            1 => ("That password was not right".to_owned(), true),
            n => (format!("That password was not right ({n} attempts)"), true),
        }
    }

    /// A character the person typed.
    pub fn push(&mut self, ch: char) {
        if self.busy || self.unlocking_at.is_some() {
            return;
        }
        // Control characters are not password material, and a very long
        // one is someone leaning on a key.
        if ch.is_control() || self.password.len() >= 1024 {
            return;
        }
        // Typing clears the refusal: the message is about the last
        // attempt, not this one.
        self.refused_at = None;
        self.password.push(ch);
    }

    pub fn backspace(&mut self) {
        if self.busy || self.unlocking_at.is_some() {
            return;
        }
        self.password.pop();
    }

    pub fn clear(&mut self) {
        self.password.clear();
    }

    /// Ask PAM, on a thread of its own.
    ///
    /// PAM delays a refusal by a second or more — which is what makes
    /// guessing expensive — so this must never run on the thread that
    /// draws. The password is moved to the worker and dropped there.
    pub fn submit(&mut self) {
        if self.busy || self.unlocking_at.is_some() || self.password.is_empty() {
            return;
        }
        self.busy = true;
        self.refused_at = None;
        let user = self.user.clone();
        let password = std::mem::take(&mut self.password);
        let sender = self.sender.clone();
        std::thread::Builder::new()
            .name("bitui-auth".to_owned())
            .spawn(move || {
                let accepted = auth::verify(&user, &password);
                // Explicit, though the move would drop it anyway: the
                // point is that this is the last place it exists.
                drop(password);
                let _ = sender.send(Verdict { accepted });
            })
            .map(|_| ())
            .unwrap_or_else(|err| {
                tracing::error!("could not start the authentication thread: {err}");
                self.busy = false;
            });
    }

    /// Collect any finished attempt. Returns true when the screen
    /// should now unlock.
    pub fn poll(&mut self, now: Instant) -> bool {
        let mut unlock = false;
        while let Ok(verdict) = self.results.try_recv() {
            self.busy = false;
            if verdict.accepted {
                self.password.clear();
                self.unlocking_at = Some(now);
                unlock = true;
            } else {
                self.attempts += 1;
                self.refused_at = Some(now);
                self.password.clear();
            }
        }
        unlock
    }
}

/// Smooth both ends, so nothing starts or stops abruptly.
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The person's real name from `/etc/passwd`, if it has one.
fn display_name_for(user: &str) -> Option<String> {
    let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
    for line in passwd.lines() {
        let mut fields = line.split(':');
        if fields.next() != Some(user) {
            continue;
        }
        // password, uid, gid, then GECOS.
        let gecos = fields.nth(3)?;
        let name = gecos.split(',').next().unwrap_or("").trim();
        if !name.is_empty() {
            return Some(name.to_owned());
        }
        return None;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lock without touching PAM or /etc/passwd.
    fn fake() -> Lock {
        let (sender, results) = std::sync::mpsc::channel();
        Lock {
            user: "someone".to_owned(),
            display_name: "Someone".to_owned(),
            password: String::new(),
            locked_at: Instant::now(),
            unlocking_at: None,
            refused_at: None,
            attempts: 0,
            busy: false,
            results,
            sender,
        }
    }

    #[test]
    fn typing_is_counted_but_never_exposed() {
        let mut lock = fake();
        for ch in "hunter2".chars() {
            lock.push(ch);
        }
        assert_eq!(lock.typed(), 7);
        lock.backspace();
        assert_eq!(lock.typed(), 6);
    }

    #[test]
    fn control_characters_are_not_password_material() {
        let mut lock = fake();
        lock.push('\n');
        lock.push('\t');
        lock.push('\u{1b}');
        assert_eq!(lock.typed(), 0);
    }

    #[test]
    fn a_password_cannot_grow_without_limit() {
        let mut lock = fake();
        for _ in 0..5000 {
            lock.push('x');
        }
        assert!(lock.typed() <= 1024, "{} characters", lock.typed());
    }

    #[test]
    fn multibyte_characters_count_as_one_dot_each() {
        let mut lock = fake();
        for ch in "pässwörd🔒".chars() {
            lock.push(ch);
        }
        assert_eq!(lock.typed(), 9);
    }

    #[test]
    fn an_empty_password_is_not_submitted_at_all() {
        let mut lock = fake();
        lock.submit();
        assert!(!lock.busy, "an empty password started an attempt");
    }

    #[test]
    fn nothing_is_typed_while_an_attempt_is_running() {
        let mut lock = fake();
        lock.busy = true;
        lock.push('x');
        lock.backspace();
        assert_eq!(lock.typed(), 0);
    }

    #[test]
    fn a_refusal_clears_the_password_and_counts_the_attempt() {
        let mut lock = fake();
        lock.push('x');
        lock.busy = true;
        lock.sender.send(Verdict { accepted: false }).unwrap();
        let unlocked = lock.poll(Instant::now());
        assert!(!unlocked);
        assert_eq!(lock.attempts, 1);
        assert_eq!(lock.typed(), 0, "the password outlived a failed attempt");
        assert!(!lock.busy);
    }

    #[test]
    fn an_acceptance_unlocks_and_leaves_no_password_behind() {
        let mut lock = fake();
        lock.push('x');
        lock.busy = true;
        lock.sender.send(Verdict { accepted: true }).unwrap();
        assert!(lock.poll(Instant::now()));
        assert_eq!(lock.typed(), 0);
    }

    #[test]
    fn the_fade_runs_from_nothing_to_everything_and_back() {
        let lock = fake();
        let start = lock.locked_at;
        assert!(lock.reveal(start) < 0.05, "starts hidden");
        assert!(
            (lock.reveal(start + FADE) - 1.0).abs() < 0.01,
            "ends fully shown"
        );
        // And stays there rather than overshooting.
        assert!((lock.reveal(start + FADE * 4) - 1.0).abs() < 0.01);
    }

    #[test]
    fn unlocking_fades_out_and_then_finishes() {
        let mut lock = fake();
        let now = Instant::now();
        lock.unlocking_at = Some(now);
        assert!(lock.reveal(now) > 0.95, "starts from fully shown");
        assert!(lock.reveal(now + FADE) < 0.05, "ends hidden");
        assert!(!lock.finished(now));
        assert!(lock.finished(now + FADE));
    }

    #[test]
    fn the_shake_settles_rather_than_running_for_ever() {
        let mut lock = fake();
        let now = Instant::now();
        assert_eq!(lock.shake(now), 0.0, "no shake before a refusal");
        lock.refused_at = Some(now);
        let early = lock.shake(now + Duration::from_millis(60)).abs();
        let late = lock.shake(now + Duration::from_millis(360)).abs();
        assert!(early > 1.0, "the shake should be visible at first: {early}");
        assert!(late < early, "it should decay: {late} vs {early}");
        assert_eq!(lock.shake(now + SHAKE), 0.0, "and stop");
        assert!(lock.shake(now + SHAKE * 2).abs() < 0.001);
    }

    #[test]
    fn the_shake_never_throws_the_card_off_the_screen() {
        let mut lock = fake();
        let now = Instant::now();
        lock.refused_at = Some(now);
        for step in 0..100 {
            let at = now + Duration::from_millis(step * 5);
            assert!(
                lock.shake(at).abs() <= SHAKE_DISTANCE + 0.01,
                "shake of {} at step {step}",
                lock.shake(at)
            );
        }
    }

    #[test]
    fn typing_again_clears_the_refusal_message_but_not_the_count() {
        let mut lock = fake();
        lock.refused_at = Some(Instant::now());
        lock.attempts = 1;
        lock.push('a');
        assert!(lock.refused_at.is_none());
        assert_eq!(lock.attempts, 1, "the count is history, not a message");
    }

    #[test]
    fn the_caption_says_what_is_happening() {
        let mut lock = fake();
        assert!(!lock.caption().1, "the first prompt is not an error");
        lock.attempts = 1;
        assert!(lock.caption().1, "a refusal is an error");
        lock.busy = true;
        assert!(!lock.caption().1, "checking is not an error");
    }

    #[test]
    fn a_lock_that_is_doing_nothing_does_not_ask_for_frames() {
        let mut lock = fake();
        let long_after = lock.locked_at + FADE * 10;
        assert!(!lock.animating(long_after), "idle lock kept redrawing");
        lock.busy = true;
        assert!(lock.animating(long_after), "a running check must redraw");
    }
}

/// What a lock surface currently holds a painting of.
///
/// Every number the painter reads, so a frame is repainted when — and
/// only when — one of them changes. The reveal and the shake are
/// quantised: they are floats that change every frame while animating,
/// and repainting on the raw value would repaint on a change too small
/// to see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockKeyFrame {
    pub width: i32,
    pub height: i32,
    pub typed: usize,
    pub attempts: u32,
    pub busy: bool,
    pub clock: String,
    pub reveal: i32,
    pub shake: i32,
}

/// Round an animation value to a step small enough to be smooth and
/// large enough to skip repaints nobody can see.
pub fn quantise(value: f32) -> i32 {
    (value * 64.0).round() as i32
}

impl crate::state::BitUiState {
    /// Lock the screen, or say why not.
    ///
    /// Returns an error the caller can show the user. It refuses rather
    /// than locking a screen with no way to authenticate.
    pub fn lock_screen(&mut self) -> Result<(), String> {
        if self.lock.is_some() {
            return Ok(());
        }
        let Some(lock) = Lock::new() else {
            return Err(
                "the screen cannot be locked: no PAM service is installed, \
                 so it could not be unlocked again"
                    .to_owned(),
            );
        };
        tracing::info!("locking the screen for {}", lock.user);

        // Anything already open would be on top of the lock or taking
        // its keys. Close it before the screen goes down.
        self.close_popover();
        if self.launcher_open() {
            self.hide_applications();
        }

        self.lock = Some(lock);
        // Every surface is repainted from scratch on the next frame.
        for surface in &mut self.lock_surfaces {
            surface.invalidate();
        }
        Ok(())
    }

    /// A key typed at the lock screen.
    pub fn on_lock_key(&mut self, key: crate::input::dispatch::LockKey) {
        use crate::input::dispatch::LockKey;
        let Some(lock) = self.lock.as_mut() else {
            return;
        };
        match key {
            LockKey::Text(ch) => lock.push(ch),
            LockKey::Backspace => lock.backspace(),
            LockKey::Clear => lock.clear(),
            LockKey::Submit => lock.submit(),
            LockKey::Swallow => {}
        }
    }

    /// Move the lock on: collect any finished attempt, and drop the
    /// lock once it has finished fading out.
    ///
    /// Returns true when something changed and the screen must be
    /// redrawn.
    pub fn refresh_lock(&mut self, now: std::time::Instant) -> bool {
        let Some(lock) = self.lock.as_mut() else {
            return false;
        };
        let unlocked = lock.poll(now);
        if unlocked {
            tracing::info!("unlocked");
        }
        if lock.finished(now) {
            self.lock = None;
            // Nothing of the lock stays in a buffer afterwards.
            for surface in &mut self.lock_surfaces {
                surface.invalidate();
            }
            return true;
        }
        let animating = self.lock.as_ref().is_some_and(|lock| lock.animating(now));
        unlocked || animating
    }

    /// Whether the session is locked. Used to keep input away from
    /// clients, and to stop anything that would draw over the lock.
    pub fn is_locked(&self) -> bool {
        self.lock.is_some()
    }
}

impl crate::state::BitUiState {
    /// Which screen this is, by position in the space's list.
    ///
    /// The lock keeps one buffer per screen and this is how a render
    /// pass finds its own.
    pub fn output_index(&self, output: &smithay::output::Output) -> Option<usize> {
        self.space.outputs().position(|other| other == output)
    }

    /// Repaint each screen's lock surface if anything it shows has
    /// changed.
    pub fn refresh_lock_surfaces(&mut self, now: std::time::Instant) {
        if self.lock.is_none() {
            return;
        }

        let screens: Vec<(usize, smithay::utils::Rectangle<i32, smithay::utils::Logical>)> = self
            .space
            .outputs()
            .enumerate()
            .filter_map(|(index, output)| {
                self.space.output_geometry(output).map(|rect| (index, rect))
            })
            .collect();

        if self.lock_surfaces.len() < screens.len() {
            self.lock_surfaces
                .resize_with(screens.len(), crate::shell::painted::Painted::new);
        }

        let Some(lock) = self.lock.as_ref() else {
            return;
        };
        let clock = clock_now();
        let (caption, caption_is_error) = lock.caption();
        let reveal = lock.reveal(now);
        let shake = lock.shake(now);
        let typed = lock.typed();
        let attempts = lock.attempts;
        let busy = lock.busy;
        let display_name = lock.display_name.clone();
        // A split borrow so the surfaces and the fonts can be held at
        // once. No picture: the renderer leaves the wallpaper behind
        // this surface, so the lock never holds a copy of it.
        let crate::state::BitUiState {
            lock_surfaces,
            font,
            font_strong,
            ..
        } = self;

        for (index, rect) in screens {
            let key = LockKeyFrame {
                width: rect.size.w,
                height: rect.size.h,
                typed,
                attempts,
                busy,
                clock: clock.clone(),
                reveal: quantise(reveal),
                shake: quantise(shake),
            };

            let Some(surface) = lock_surfaces.get_mut(index) else {
                continue;
            };
            let (Some(font), Some(strong)) = (font.as_mut(), font_strong.as_mut()) else {
                continue;
            };
            let caption = caption.as_str();
            let display_name = display_name.as_str();
            let clock = clock.as_str();

            surface.ensure(rect.size.w, rect.size.h, &key, |canvas| {
                paint::paint(
                    canvas,
                    font,
                    strong,
                    &paint::Screen {
                        size: rect.size,
                        typed,
                        display_name,
                        caption,
                        caption_is_error,
                        clock,
                        busy,
                        reveal,
                        shake,
                    },
                );
            });
        }
    }
}

/// The time, as the lock screen shows it.
///
/// Computed from the system clock without a date library, the same way
/// the login screen does it, so the two agree to the minute.
fn clock_now() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or(0);
    let local = now as i64 + local_offset_seconds();
    let minutes_today = local.rem_euclid(86_400) / 60;
    format!("{:02}:{:02}", minutes_today / 60, minutes_today % 60)
}

/// Seconds east of UTC, read once from the TZ database via libc.
fn local_offset_seconds() -> i64 {
    extern "C" {
        fn time(t: *mut i64) -> i64;
        fn localtime_r(t: *const i64, tm: *mut Tm) -> *mut Tm;
    }
    #[repr(C)]
    #[derive(Default)]
    struct Tm {
        sec: i32,
        min: i32,
        hour: i32,
        mday: i32,
        mon: i32,
        year: i32,
        wday: i32,
        yday: i32,
        isdst: i32,
        gmtoff: i64,
        zone: *const i8,
    }
    let mut tm = Tm {
        zone: std::ptr::null(),
        ..Default::default()
    };
    // SAFETY: both pointers are to live, correctly sized values.
    unsafe {
        let mut t: i64 = 0;
        time(&mut t);
        if localtime_r(&t, &mut tm).is_null() {
            return 0;
        }
    }
    tm.gmtoff
}

#[cfg(test)]
mod render_tests {
    use super::*;
    use crate::shell::draw::canvas::Canvas;
    use crate::shell::draw::text::Font;
    use smithay::utils::Size;

    /// A review render, so the lock screen can be looked at without
    /// locking the machine it is being developed on.
    #[test]
    fn the_lock_screen_renders_for_review() {
        let (Some(mut font), Some(mut strong)) =
            (Font::discover(None), Font::discover_strong(None))
        else {
            eprintln!("no fonts here; skipping");
            return;
        };
        let (width, height) = (1280, 800);

        for (name, typed, attempts, busy, reveal, shake) in [
            ("lock", 7usize, 0u32, false, 1.0f32, 0.0f32),
            ("lock-wrong", 0, 2, false, 1.0, 6.0),
            ("lock-checking", 0, 0, true, 1.0, 0.0),
            ("lock-fading-in", 3, 0, false, 0.35, 0.0),
        ] {
            let mut data = vec![0u8; (width * height * 4) as usize];
            let caption = if busy {
                "Checking…"
            } else if attempts > 0 {
                "That password was not right (2 attempts)"
            } else {
                "Enter your password"
            };
            {
                let mut canvas = Canvas::new(&mut data, width, height).unwrap();
                paint::paint(
                    &mut canvas,
                    &mut font,
                    &mut strong,
                    &paint::Screen {
                        size: Size::from((width, height)),
                        typed,
                        display_name: "Simon",
                        caption,
                        caption_is_error: attempts > 0,
                        clock: "09:41",
                        busy,
                        reveal,
                        shake,
                    },
                );
            }
            bitui_draw::canvas::dump_reference_image(name, &data, width, height);

            // Once fully locked the scrim must be dark enough
            // everywhere that the wallpaper behind it cannot be read.
            // It is deliberately not fully opaque — the picture should
            // still be visible as a picture — so this is a floor, not
            // a demand for 1.0.
            if reveal >= 1.0 {
                let canvas = Canvas::new(&mut data, width, height).unwrap();
                for (x, y) in [
                    (0, 0),
                    (width - 1, 0),
                    (0, height - 1),
                    (width - 1, height - 1),
                    (width / 2, height / 2),
                ] {
                    let pixel = canvas.pixel(x, y).expect("a pixel");
                    assert!(
                        pixel.a > 0.70,
                        "{name}: only {:.2} opaque at {x},{y}",
                        pixel.a
                    );
                }
            }
        }
    }
}
