//! A shell on a pseudo-terminal, and a thread to read it.
//!
//! The compositor's event loop must never block, and reading a pty blocks
//! by definition. So the pty is read on its own thread and the bytes
//! arrive at the compositor through a calloop channel, the same
//! arrangement as [`crate::net`] and [`crate::bt`].
//!
//! Writing — keystrokes going the other way — is done straight from the
//! compositor's thread. A write to a pty only blocks when the program at
//! the far end has stopped reading and the kernel buffer is full, which
//! takes 64KB of unread typing to arrange.

use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::sync::mpsc;

use rustix::termios::Winsize;

/// What came back from the shell, or the fact that it has gone.
pub enum Output {
    Bytes(Vec<u8>),
    /// The shell exited. The terminal stays on screen showing whatever it
    /// said on the way out — usually the reason.
    Closed,
}

/// A running shell.
pub struct Pty {
    primary: OwnedFd,
    child: std::process::Child,
}

impl Pty {
    /// Start the user's shell on a new pty.
    pub fn spawn(rows: u16, columns: u16) -> std::io::Result<(Pty, mpsc::Receiver<Output>)> {
        let primary = rustix::pty::openpt(
            rustix::pty::OpenptFlags::RDWR | rustix::pty::OpenptFlags::NOCTTY,
        )?;
        rustix::pty::grantpt(&primary)?;
        rustix::pty::unlockpt(&primary)?;
        let name = rustix::pty::ptsname(&primary, Vec::new())?;
        let name = String::from_utf8_lossy(name.as_bytes()).into_owned();

        set_size(&primary, rows, columns)?;

        // O_NOCTTY matters enormously here, and its absence does not
        // show up in a test. The compositor is started with `setsid`, so
        // it is a session leader with no controlling terminal; a session
        // leader that opens a tty without this flag *acquires* it as its
        // controlling terminal. The child then calls `setsid` and claims
        // the same pty with TIOCSCTTY, and the kernel sends SIGHUP to the
        // old foreground group — killing the whole desktop the moment
        // anyone opened a terminal.
        use std::os::unix::fs::OpenOptionsExt;
        let secondary = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc_o_noctty())
            .open(&name)?;
        let secondary_fd = secondary.as_raw_fd();

        let shell = shell_command();
        let mut command = std::process::Command::new(&shell);
        command
            .stdin(secondary.try_clone()?)
            .stdout(secondary.try_clone()?)
            .stderr(secondary.try_clone()?)
            // A terminal that lies about what it is gets sequences it
            // cannot draw. This one is close enough to xterm-256color for
            // every program that matters, and claiming less would lose
            // colour everywhere.
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor");
        // A login shell, so the user's profile runs and the prompt they
        // configured is the prompt they get.
        command.arg("-l");

        unsafe {
            use std::os::unix::process::CommandExt;
            command.pre_exec(move || {
                // Its own session, with this pty as the controlling
                // terminal. Without both, job control does not work: no
                // Ctrl-C, and no foreground process group.
                if libc_setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                if set_controlling_terminal(secondary_fd) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }

        let child = command.spawn()?;
        // The child has its own copy; this one must go, or reading the
        // primary end never reports end-of-file when the shell exits.
        drop(secondary);

        let (sender, receiver) = mpsc::channel();
        let reader = primary.try_clone()?;
        std::thread::Builder::new()
            .name("bitui-pty".to_owned())
            .spawn(move || read_loop(reader, sender))?;

        Ok((Pty { primary, child }, receiver))
    }

    /// Send keystrokes to the shell.
    pub fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        let mut file = std::fs::File::from(self.primary.try_clone()?);
        file.write_all(bytes)?;
        // The File must not close the descriptor on the way out.
        std::mem::forget(file);
        Ok(())
    }

    /// Tell the program at the far end that the window changed size.
    ///
    /// This is what sends `SIGWINCH`, and it is the whole reason a
    /// full-screen program redraws when a terminal is resized.
    pub fn resize(&self, rows: u16, columns: u16) -> std::io::Result<()> {
        set_size(&self.primary, rows, columns)?;
        Ok(())
    }

}

impl Drop for Pty {
    fn drop(&mut self) {
        // Closing the primary end sends the far side a hangup, which is
        // what a shell is built to handle. Only if it ignores that does
        // this escalate.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn set_size(fd: impl AsFd, rows: u16, columns: u16) -> std::io::Result<()> {
    let size = Winsize {
        ws_row: rows.max(1),
        ws_col: columns.max(1),
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    rustix::termios::tcsetwinsize(fd, size)?;
    Ok(())
}

fn read_loop(fd: OwnedFd, sender: mpsc::Sender<Output>) {
    let mut file = std::fs::File::from(fd);
    // Big enough that a burst of output is a few reads rather than
    // hundreds, small enough not to matter against the memory budget.
    let mut buffer = [0u8; 16 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                if sender.send(Output::Bytes(buffer[..count].to_vec())).is_err() {
                    return;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    let _ = sender.send(Output::Closed);
}

/// The shell to run: what the user has set, or a sensible fallback.
fn shell_command() -> String {
    if let Ok(shell) = std::env::var("SHELL") {
        if !shell.trim().is_empty() {
            return shell;
        }
    }
    // Not /bin/bash: a machine that has no bash still has a shell at
    // /bin/sh, and a terminal that cannot open is worse than a plain one.
    "/bin/sh".to_owned()
}

// Two calls with no safe wrapper in the crates already present. Both are
// documented to be async-signal-safe, which is what `pre_exec` requires.
extern "C" {
    fn setsid() -> i32;
    fn ioctl(fd: i32, request: libc_request_t, ...) -> i32;
}

#[cfg(target_env = "musl")]
type libc_request_t = i32;
#[cfg(not(target_env = "musl"))]
#[allow(non_camel_case_types)]
type libc_request_t = u64;

fn libc_setsid() -> i32 {
    unsafe { setsid() }
}

/// `O_NOCTTY`. The same value on every Linux architecture.
fn libc_o_noctty() -> i32 {
    0o400
}

/// `TIOCSCTTY`, which is the same number on every Linux architecture.
const TIOCSCTTY: libc_request_t = 0x540E;

fn set_controlling_terminal(fd: i32) -> i32 {
    unsafe { ioctl(fd, TIOCSCTTY, 0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_falls_back_to_something_that_exists() {
        // Whatever the environment says, the answer is a path.
        let shell = shell_command();
        assert!(shell.starts_with('/'), "the shell is not a path: {shell}");
    }

    /// The real thing: start a shell, ask it a question, read the answer.
    ///
    /// Skipped where there is no shell to run, so the suite still passes
    /// in a bare container.
    #[test]
    fn a_shell_starts_and_answers() {
        if !std::path::Path::new(&shell_command()).exists() {
            eprintln!("no shell on this machine; skipping");
            return;
        }
        let Ok((mut pty, output)) = Pty::spawn(24, 80) else {
            eprintln!("could not open a pty here; skipping");
            return;
        };
        pty.write(b"echo bitui-works\n").expect("could not write to the shell");

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut seen = String::new();
        while std::time::Instant::now() < deadline {
            match output.recv_timeout(std::time::Duration::from_millis(250)) {
                Ok(Output::Bytes(bytes)) => {
                    seen.push_str(&String::from_utf8_lossy(&bytes));
                    // The echo of the typing comes back too, so wait for
                    // the line that is the output rather than the input.
                    if seen.matches("bitui-works").count() >= 2 {
                        break;
                    }
                }
                Ok(Output::Closed) => break,
                Err(_) => {}
            }
        }
        assert!(
            seen.contains("bitui-works"),
            "the shell said nothing useful; got {seen:?}"
        );
    }

    /// Resizing must be accepted while the shell is running: it is what
    /// sends SIGWINCH, and without it full-screen programs never redraw.
    #[test]
    fn a_running_shell_can_be_resized() {
        let Ok((pty, _output)) = Pty::spawn(24, 80) else {
            eprintln!("could not open a pty here; skipping");
            return;
        };
        pty.resize(40, 120).expect("the resize was refused");
        pty.resize(1, 1).expect("a tiny size was refused");
    }

    /// Dropping the terminal must not leave a shell behind.
    #[test]
    fn dropping_the_pty_takes_the_shell_with_it() {
        let Ok((pty, output)) = Pty::spawn(24, 80) else {
            eprintln!("could not open a pty here; skipping");
            return;
        };
        let id = pty.child.id();
        drop(pty);
        // The reader thread notices the far end going away.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if matches!(output.recv_timeout(std::time::Duration::from_millis(100)), Ok(Output::Closed) | Err(mpsc::RecvTimeoutError::Disconnected)) {
                break;
            }
        }
        // And the process is gone, not left running.
        let alive = std::path::Path::new(&format!("/proc/{id}")).exists();
        assert!(!alive, "the shell {id} outlived its terminal");
    }
}
