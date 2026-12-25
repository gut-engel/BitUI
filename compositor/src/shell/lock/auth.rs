//! Checking a password, so the screen can be unlocked.
//!
//! # Why this is the smallest module in BitUI
//!
//! BitUI does not implement authentication. The login screen is a greetd
//! greeter precisely so that PAM and session startup — the parts where a
//! mistake is a way into the machine rather than a bug — belong to
//! something that has been doing it for years.
//!
//! A lock screen cannot delegate in the same way: there is no daemon
//! waiting to be asked whether this user's password is right. So this
//! module does the one thing that cannot be avoided, and nothing else.
//! It runs a PAM conversation for a single account, answers the prompt
//! for a password and nothing else, and reports yes or no.
//!
//! It needs no privileges. `pam_unix` checks a password through
//! `unix_chkpwd`, which is setuid, so a plain user process can verify
//! *its own* password. BitUI never runs as root and never reads
//! `/etc/shadow`.
//!
//! # The rule this module exists to keep
//!
//! **Never lock a screen that cannot be unlocked.** If the PAM service
//! file is missing, PAM will refuse every password, and a lock screen
//! that refuses every password is a reboot. [`available`] is checked
//! before the screen is ever locked, and the lock is refused if it fails.

use std::ffi::{c_char, c_int, c_void, CString};
use std::path::Path;

/// The PAM service to authenticate against, in order of preference.
///
/// BitUI installs the first. The rest are what a machine without it is
/// likely to have, and using one of those is much better than refusing
/// to lock at all — they authenticate the same person against the same
/// password database.
const SERVICES: &[&str] = &["bitui", "swaylock", "login", "system-auth"];

/// Which PAM service to use, or `None` when the machine has none of
/// them and locking must therefore be refused.
pub fn service() -> Option<&'static str> {
    SERVICES
        .iter()
        .copied()
        .find(|name| Path::new("/etc/pam.d").join(name).exists())
}

/// Whether locking the screen is safe: is there any way to unlock it.
pub fn available() -> bool {
    service().is_some()
}

// --- the PAM C interface --------------------------------------------------
//
// Hand-written rather than pulled from a crate: this is four functions
// and two structs, and the alternative is a dependency with its own
// unsafe code in the one place where the code should be readable in
// full.

const PAM_SUCCESS: c_int = 0;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_CONV_ERR: c_int = 19;
const PAM_DISALLOW_NULL_AUTHTOK: c_int = 0x0001;

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}

#[repr(C)]
struct PamConv {
    conv: Option<
        extern "C" fn(c_int, *mut *const PamMessage, *mut *mut PamResponse, *mut c_void) -> c_int,
    >,
    appdata_ptr: *mut c_void,
}

#[link(name = "pam")]
extern "C" {
    fn pam_start(
        service: *const c_char,
        user: *const c_char,
        conv: *const PamConv,
        handle: *mut *mut c_void,
    ) -> c_int;
    fn pam_authenticate(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_end(handle: *mut c_void, status: c_int) -> c_int;
}

extern "C" {
    fn calloc(count: usize, size: usize) -> *mut c_void;
    fn malloc(size: usize) -> *mut c_void;
    fn free(ptr: *mut c_void);
}

/// What the conversation function is given: the password to hand back.
struct Conversation {
    password: CString,
}

/// Answer PAM's questions.
///
/// PAM owns everything this returns and frees it with `free`, so the
/// array and each string in it are allocated with the C allocator and
/// never with Rust's.
extern "C" fn converse(
    count: c_int,
    messages: *mut *const PamMessage,
    responses: *mut *mut PamResponse,
    appdata: *mut c_void,
) -> c_int {
    if count <= 0 || messages.is_null() || responses.is_null() || appdata.is_null() {
        return PAM_CONV_ERR;
    }
    let count = count as usize;
    // A sane upper bound. A stack asking for thousands of answers is
    // misconfigured, and allocating for it is not this code's job.
    if count > 32 {
        return PAM_CONV_ERR;
    }

    // SAFETY: `appdata` is the pointer handed to `pam_start` below, which
    // lives for the whole call to `pam_authenticate`.
    let conversation = unsafe { &*(appdata as *const Conversation) };

    let array = unsafe { calloc(count, std::mem::size_of::<PamResponse>()) } as *mut PamResponse;
    if array.is_null() {
        return PAM_CONV_ERR;
    }

    for index in 0..count {
        // SAFETY: PAM guarantees `count` message pointers.
        let message = unsafe { *messages.add(index) };
        let style = if message.is_null() {
            -1
        } else {
            unsafe { (*message).msg_style }
        };

        let reply: *mut c_char = match style {
            // The only question this answers. Everything else — an
            // informational message, an error, a prompt for a username —
            // gets an empty answer, because a lock screen knows who is
            // logged in and has exactly one secret to offer.
            PAM_PROMPT_ECHO_OFF | PAM_PROMPT_ECHO_ON => {
                let bytes = conversation.password.as_bytes_with_nul();
                let copy = unsafe { malloc(bytes.len()) } as *mut c_char;
                if copy.is_null() {
                    unsafe { free_responses(array, index) };
                    return PAM_CONV_ERR;
                }
                unsafe {
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), copy as *mut u8, bytes.len());
                }
                copy
            }
            _ => std::ptr::null_mut(),
        };

        unsafe {
            (*array.add(index)).resp = reply;
            (*array.add(index)).resp_retcode = 0;
        }
    }

    unsafe { *responses = array };
    PAM_SUCCESS
}

/// Free a partly-built response array after an allocation failure.
///
/// # Safety
/// `array` must be a `calloc`ed array with at least `filled` initialised
/// entries.
unsafe fn free_responses(array: *mut PamResponse, filled: usize) {
    for index in 0..filled {
        let response = (*array.add(index)).resp;
        if !response.is_null() {
            free(response as *mut c_void);
        }
    }
    free(array as *mut c_void);
}

/// Whether `password` is `user`'s password.
///
/// Blocking, and deliberately slow to fail: PAM delays a rejection by a
/// second or more, which is what makes guessing expensive. Never call it
/// on the thread that draws.
pub fn verify(user: &str, password: &str) -> bool {
    let Some(service) = service() else {
        // No service file means PAM would refuse everything. Say no
        // clearly rather than appearing to check.
        tracing::error!("no PAM service for the lock screen; cannot authenticate");
        return false;
    };

    let (Ok(service_c), Ok(user_c), Ok(password_c)) = (
        CString::new(service),
        CString::new(user),
        // A password with a NUL in it cannot be passed to PAM at all.
        // It is also not a password anyone can type.
        CString::new(password),
    ) else {
        return false;
    };

    let conversation = Conversation {
        password: password_c,
    };
    let conv = PamConv {
        conv: Some(converse),
        appdata_ptr: &conversation as *const Conversation as *mut c_void,
    };

    let mut handle: *mut c_void = std::ptr::null_mut();
    // SAFETY: all three strings outlive the call, and `handle` is only
    // read when the call succeeded.
    let started = unsafe {
        pam_start(
            service_c.as_ptr(),
            user_c.as_ptr(),
            &conv as *const PamConv,
            &mut handle,
        )
    };
    if started != PAM_SUCCESS || handle.is_null() {
        tracing::error!("pam_start failed for service {service} ({started})");
        return false;
    }

    // DISALLOW_NULL_AUTHTOK: an empty password must never be accepted,
    // whatever the stack says.
    let result = unsafe { pam_authenticate(handle, PAM_DISALLOW_NULL_AUTHTOK) };
    unsafe { pam_end(handle, result) };

    result == PAM_SUCCESS
}

/// The account the session belongs to.
pub fn current_user() -> Option<String> {
    if let Ok(name) = std::env::var("USER") {
        if !name.is_empty() {
            return Some(name);
        }
    }
    // $USER is not always set under a display manager.
    let uid = unsafe { getuid() };
    let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
    for line in passwd.lines() {
        let mut fields = line.split(':');
        let name = fields.next()?;
        let _password = fields.next();
        let line_uid: u32 = fields.next()?.parse().ok()?;
        if line_uid == uid {
            return Some(name.to_owned());
        }
    }
    None
}

extern "C" {
    fn getuid() -> u32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_is_only_chosen_if_its_file_exists() {
        // Whatever this machine has, the answer must be a service whose
        // file is really there — never a guess.
        if let Some(name) = service() {
            assert!(
                Path::new("/etc/pam.d").join(name).exists(),
                "chose {name}, which does not exist"
            );
            assert!(SERVICES.contains(&name));
        }
    }

    #[test]
    fn availability_and_service_agree() {
        assert_eq!(available(), service().is_some());
    }

    #[test]
    fn the_current_user_is_a_real_account() {
        // Not asserting *which*, because that depends on who runs the
        // tests — only that it is an account on this machine.
        if let Some(user) = current_user() {
            let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
            assert!(
                passwd.lines().any(|line| line.starts_with(&format!("{user}:"))),
                "{user} is not in /etc/passwd"
            );
        }
    }

    // There is deliberately no test here that calls `verify`.
    //
    // An earlier version of this file had one: it checked that an empty
    // password is refused, by asking PAM. It passed, and it was a bad
    // test. `pam_faillock` is in the stack on most distributions with
    // `deny=3` by default, so running the suite three times locked the
    // developer's own account out of the machine. A test that costs the
    // person running it their login is not worth the coverage.
    //
    // What guards an empty password is PAM_DISALLOW_NULL_AUTHTOK in
    // `verify`, and the `is_empty` check in `Lock::submit` before it
    // ever gets that far — which *is* tested, without PAM, in
    // `an_empty_password_is_not_submitted_at_all`.

    #[test]
    fn the_services_are_tried_in_order_of_preference() {
        // BitUI's own first, so a machine that has one is not silently
        // authenticating against something else's policy.
        assert_eq!(SERVICES.first(), Some(&"bitui"));
        assert!(SERVICES.contains(&"login"));
    }
}
