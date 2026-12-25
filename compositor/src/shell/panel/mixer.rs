//! The volume, set and read without stopping the compositor to do it.
//!
//! # The bug this module exists to fix
//!
//! The volume lives in WirePlumber, and the only way to reach it is to run
//! `wpctl`. That is a process: fork, exec, link, connect to PipeWire, talk,
//! exit — several milliseconds at best, and tens of them on a busy machine.
//!
//! The Control Centre's slider used to do that **inline, on the compositor's
//! own thread, once per pointer-motion event**. Dragging the slider across
//! its track produces hundreds of motion events, so a single drag forked
//! hundreds of processes and blocked the event loop on every one of them.
//! The pointer stuttered, the frame rate collapsed, and the slider lagged
//! behind the finger by however far it had got — which is exactly what
//! "the volume slider is bugged and weird" looks like from the outside.
//!
//! The 2-second poller made it worse: while the Control Centre was open it
//! ran `wpctl get-volume` — another blocking process — and wrote the result
//! straight over whatever the user was in the middle of dragging, so the knob
//! jumped backwards every couple of seconds.
//!
//! # What this does instead
//!
//! One worker thread owns `wpctl`. The compositor sends it a wanted value and
//! returns immediately, never blocking and never forking. The worker
//! **coalesces**: before acting it drains everything else waiting in the
//! channel and keeps only the newest value, so a drag that produced three
//! hundred positions costs however many `wpctl` runs fit in the time the drag
//! took — typically a handful — and always ends on the value the user let go
//! at. Reads go the same way and come back over a calloop channel.
//!
//! The compositor is therefore never slower than the pointer, and the volume
//! is never further behind than one `wpctl` run.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use smithay::reexports::calloop::channel::{self, Channel, Event};
use smithay::reexports::calloop::LoopHandle;

use crate::state::BitUiState;

/// How often the volume is re-read while the Control Centre is open.
///
/// The same cadence as the other readings. Nothing else on the machine is
/// likely to move the volume while the user is looking at the slider, so
/// this is a safety net rather than a feed.
const POLL: Duration = Duration::from_secs(2);

/// What the worker is being asked to do.
enum Request {
    Set(f32),
    Read,
}

/// The handle the compositor keeps.
///
/// Dropping it ends the worker thread, which is what happens when the
/// compositor exits.
#[derive(Debug)]
pub struct Mixer {
    requests: mpsc::Sender<Request>,
    /// The value last sent, so an unchanged one is not sent again. A pointer
    /// that moves along the slider without crossing into the next percent
    /// has not changed the volume.
    last_sent: std::cell::Cell<Option<i32>>,
    /// When a read was last asked for, so the poller cannot queue one per
    /// frame.
    last_read: std::cell::Cell<Option<Instant>>,
}

impl Mixer {
    /// Ask for a volume, as a fraction from 0 to 1.
    ///
    /// Returns at once. Values that round to the same whole percent are
    /// dropped here rather than queued, because they would set the same
    /// volume twice.
    pub fn set(&self, fraction: f32) {
        let percent = (fraction.clamp(0.0, 1.0) * 100.0).round() as i32;
        if self.last_sent.get() == Some(percent) {
            return;
        }
        self.last_sent.set(Some(percent));
        self.send(Request::Set(percent as f32 / 100.0));
    }

    /// Ask what the volume is, at most once every [`POLL`].
    pub fn poll(&self, now: Instant) {
        let due = self
            .last_read
            .get()
            .is_none_or(|last| now.saturating_duration_since(last) >= POLL);
        if !due {
            return;
        }
        self.last_read.set(Some(now));
        self.send(Request::Read);
    }

    /// Forget what was last sent, so the next drag starts from a clean slate.
    ///
    /// Called when the slider is let go: the next drag may begin at the same
    /// percent the last one ended at, and that must still be sent.
    pub fn released(&self) {
        self.last_sent.set(None);
    }

    fn send(&self, request: Request) {
        if self.requests.send(request).is_err() {
            tracing::debug!("the mixer thread has gone away");
        }
    }
}

/// Start the mixer, if this machine has anything to mix with.
///
/// `None` when there is no `wpctl`, in which case the Control Centre shows no
/// Sound slider at all rather than one that does nothing.
pub fn start(loop_handle: &LoopHandle<'static, BitUiState>) -> Option<Mixer> {
    if !has_wpctl() {
        tracing::info!("no wpctl on this machine; the volume slider is not offered");
        return None;
    }

    let (snapshots, channel) = channel::channel::<f32>();
    let (requests, orders) = mpsc::channel::<Request>();

    if let Err(error) = insert_channel(loop_handle, channel) {
        tracing::warn!(%error, "could not watch the mixer channel");
        return None;
    }

    let worker = std::thread::Builder::new()
        .name("bitui-mixer".to_owned())
        .spawn(move || {
            // Blocks here until there is something to do, so an idle desktop
            // costs one sleeping thread and no wake-ups.
            while let Ok(first) = orders.recv() {
                let mut wanted = None;
                let mut read = false;
                let mut take = |request: Request| match request {
                    Request::Set(value) => wanted = Some(value),
                    Request::Read => read = true,
                };
                take(first);
                // Everything that piled up while the last `wpctl` ran. Only
                // the newest value matters: the ones before it are positions
                // the finger has already passed through.
                while let Ok(next) = orders.try_recv() {
                    take(next);
                }

                if let Some(value) = wanted {
                    apply(value);
                }
                // A read is answered after any set, so the value posted back
                // is the one that is now true. A set on its own posts
                // nothing: the compositor already draws what was asked for,
                // and echoing it back would fight a drag still in progress.
                if read {
                    if let Some(volume) = read_volume() {
                        if snapshots.send(volume).is_err() {
                            break;
                        }
                    }
                }
            }
        });

    match worker {
        Ok(_) => Some(Mixer {
            requests,
            last_sent: std::cell::Cell::new(None),
            last_read: std::cell::Cell::new(None),
        }),
        Err(error) => {
            tracing::warn!(%error, "could not start the mixer thread");
            None
        }
    }
}

fn insert_channel(
    loop_handle: &LoopHandle<'static, BitUiState>,
    channel: Channel<f32>,
) -> Result<(), Box<dyn std::error::Error>> {
    loop_handle
        .insert_source(channel, |event, _, state| {
            if let Event::Msg(volume) = event {
                state.on_volume(volume);
            }
        })
        .map_err(|error| Box::new(error) as Box<dyn std::error::Error>)?;
    Ok(())
}

/// Is `wpctl` on this machine at all?
fn has_wpctl() -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| dir.join("wpctl").is_file())
}

/// Set the volume. Runs on the worker thread, never on the compositor's.
fn apply(fraction: f32) {
    let value = format!("{:.2}", fraction.clamp(0.0, 1.0));
    let result = std::process::Command::new("wpctl")
        .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &value])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    if let Err(error) = result {
        tracing::warn!(%error, "could not set the volume");
    }
}

/// Read the volume. Runs on the worker thread, never on the compositor's.
fn read_volume() -> Option<f32> {
    let out = std::process::Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .ok()?;
    parse_volume(&String::from_utf8_lossy(&out.stdout))
}

/// `wpctl` prints "Volume: 0.42", and "Volume: 0.42 [MUTED]" when muted.
pub fn parse_volume(text: &str) -> Option<f32> {
    // The first word has to be the label: `wpctl` prints other things too,
    // and "Node 51 not found" read as a number is a volume of 5100%.
    let mut words = text.split_whitespace();
    if words.next()? != "Volume:" {
        return None;
    }
    let volume = words.next()?.parse::<f32>().ok()?;
    Some(volume.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_volume_is_read_out_of_what_wpctl_prints() {
        assert_eq!(parse_volume("Volume: 0.42\n"), Some(0.42));
        assert_eq!(parse_volume("Volume: 0.35 [MUTED]\n"), Some(0.35));
        assert_eq!(parse_volume("Volume: 1.00\n"), Some(1.0));
        assert_eq!(parse_volume(""), None);
        assert_eq!(parse_volume("Node 51 not found\n"), None);
        assert_eq!(parse_volume("Volume: banana\n"), None);
    }

    #[test]
    fn a_volume_over_one_is_brought_back_to_one() {
        // `wpctl` will report over 100% if something set it there. The
        // slider's track does not go that far, so a knob drawn from it
        // would sit outside its own groove.
        assert_eq!(parse_volume("Volume: 1.40\n"), Some(1.0));
    }

    /// A mixer whose worker is not running, for testing the coalescing
    /// decisions that happen on the compositor's side.
    fn detached() -> (Mixer, mpsc::Receiver<Request>) {
        let (requests, orders) = mpsc::channel::<Request>();
        (
            Mixer {
                requests,
                last_sent: std::cell::Cell::new(None),
                last_read: std::cell::Cell::new(None),
            },
            orders,
        )
    }

    fn sets(orders: &mpsc::Receiver<Request>) -> Vec<i32> {
        let mut seen = Vec::new();
        while let Ok(request) = orders.try_recv() {
            if let Request::Set(value) = request {
                seen.push((value * 100.0).round() as i32);
            }
        }
        seen
    }

    #[test]
    fn a_drag_that_does_not_cross_a_percent_sends_nothing_twice() {
        // The real cost of the old slider: one process per motion event.
        // Motion within a percent must not reach the worker at all.
        let (mixer, orders) = detached();
        mixer.set(0.500);
        mixer.set(0.5001);
        mixer.set(0.5049);
        assert_eq!(sets(&orders), vec![50], "only the first crossing is sent");
    }

    #[test]
    fn a_drag_across_the_track_sends_each_percent_once() {
        let (mixer, orders) = detached();
        for step in 0..=10 {
            // Ten positions a percent apart, each sampled three times, as a
            // pointer moving slowly would.
            for _ in 0..3 {
                mixer.set(0.50 + step as f32 / 100.0);
            }
        }
        assert_eq!(sets(&orders), (50..=60).collect::<Vec<_>>());
    }

    #[test]
    fn letting_go_lets_the_same_value_be_set_again() {
        // Drag to 50%, let go, drag back to 50%: the second one still has to
        // be sent, because something else may have moved the volume between.
        let (mixer, orders) = detached();
        mixer.set(0.5);
        mixer.set(0.5);
        assert_eq!(sets(&orders), vec![50]);
        mixer.released();
        mixer.set(0.5);
        assert_eq!(sets(&orders), vec![50]);
    }

    #[test]
    fn the_volume_is_not_re_read_more_often_than_the_poll_interval() {
        let (mixer, orders) = detached();
        let start = Instant::now();
        mixer.poll(start);
        mixer.poll(start + Duration::from_millis(16));
        mixer.poll(start + Duration::from_millis(500));
        let reads = {
            let mut count = 0;
            while let Ok(request) = orders.try_recv() {
                if matches!(request, Request::Read) {
                    count += 1;
                }
            }
            count
        };
        assert_eq!(reads, 1, "a frame timer must not become a process spawner");

        mixer.poll(start + POLL);
        let later = orders.try_recv().is_ok();
        assert!(later, "the next poll after the interval is allowed");
    }

    #[test]
    fn a_value_outside_the_track_is_clamped_before_it_is_sent() {
        let (mixer, orders) = detached();
        mixer.set(-3.0);
        mixer.set(9.0);
        assert_eq!(sets(&orders), vec![0, 100]);
    }
}
