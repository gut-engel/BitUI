//! Shutting down cleanly when asked to.
//!
//! Without this, a `SIGTERM` — what a session manager sends at logout,
//! and what `kill` sends by default — tears the process down with no
//! unwinding, so [`Drop`] never runs and the shell behind the pty is
//! orphaned. One terminal killed that way leaves one shell behind
//! forever.

use std::sync::atomic::{AtomicBool, Ordering};

static ASKED_TO_STOP: AtomicBool = AtomicBool::new(false);
/// Which signal arrived, for the log. Zero until one does.
static WHICH: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// The only thing the handler does. Setting an atomic is one of the few
/// operations that is safe inside a signal handler; anything that
/// allocates or takes a lock is not.
extern "C" fn note_signal(signal: i32) {
    WHICH.store(signal, Ordering::SeqCst);
    ASKED_TO_STOP.store(true, Ordering::SeqCst);
}

/// Which signal asked, for the log.
pub fn which() -> i32 {
    WHICH.load(Ordering::SeqCst)
}

extern "C" {
    fn signal(signal: i32, handler: usize) -> usize;
}

const SIGHUP: i32 = 1;
const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;

/// Ask to be told about the signals that mean "stop", rather than being
/// killed outright by them.
pub fn listen() {
    let handler = note_signal as extern "C" fn(i32) as usize;
    for number in [SIGHUP, SIGINT, SIGTERM] {
        // Safe: the handler does nothing but set an atomic, and the
        // return value is the previous handler, which is not wanted.
        unsafe {
            signal(number, handler);
        }
    }
}

/// Whether one of those signals has arrived.
pub fn asked_to_stop() -> bool {
    ASKED_TO_STOP.load(Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing has been raised, so nothing should be reported. Mostly
    /// this pins down that the flag starts clear: a terminal that
    /// believes it has been asked to stop before it starts exits
    /// immediately.
    #[test]
    fn nothing_is_pending_to_begin_with() {
        assert!(!asked_to_stop());
    }

    /// Installing the handlers must not itself look like a signal.
    #[test]
    fn listening_does_not_set_the_flag() {
        listen();
        assert!(!asked_to_stop());
    }
}
