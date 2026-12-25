//! Process-scope tracking: what the RED window control actually kills.
//!
//! RED must terminate an application's *whole* process scope — its helpers,
//! renderers and daemons — so nothing survives in the background. GREY, by
//! contrast, is an ordinary close request that leaves the application's
//! lifecycle alone.
//!
//! Getting this wrong is serious. Killing one cgroup too far up the tree logs
//! the user out of their session. So BitUI does not guess at process trees by
//! walking `/proc` and matching parents:
//!
//! 1. Applications BitUI launches are started in a **systemd transient
//!    scope** (`app-bitui-<id>-<pid>.scope`). The scope *is* the boundary.
//! 2. For any client, the compositor reads its PID from the Wayland socket's
//!    peer credentials and resolves it to a cgroup via `/proc/<pid>/cgroup`.
//! 3. That cgroup is then **vetted** ([`classify`]) before anything is
//!    signalled. Anything that is not clearly a single application's scope is
//!    refused, and BitUI falls back to the process group — never wider.
//!
//! The vetting rules are pure logic and tested below, because a bug there is
//! the difference between quitting an app and ending the session.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::process::{Pid, Signal};

/// Where a force-kill should send its signals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KillTarget {
    /// Every process in this cgroup (a path relative to the cgroup v2 root).
    Cgroup(PathBuf),
    /// Every process in this process group. Used when there is no trustworthy
    /// cgroup; narrower than a cgroup but always safe.
    ProcessGroup(u32),
    /// A single process. The last resort.
    Process(u32),
}

/// The verdict on a candidate cgroup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Safe to signal everything in it.
    Safe,
    /// Refused, with a reason fit to show the user in the confirmation dialog.
    Refused(&'static str),
}

/// cgroup path components that must never be the kill target, because they
/// contain the user's whole session rather than one application.
const NEVER_KILL: &[&str] = &[
    "user.slice",
    "-.slice",
    "system.slice",
    "app.slice",
    "session.slice",
    "init.scope",
    "user@",            // user@1000.service: the entire user manager
    "session-",         // session-2.scope: the whole login session
    "dbus-broker",
    "systemd-logind",
];

/// Decide whether `candidate` may be force-killed, given the compositor's own
/// cgroup `own`. Both are cgroup v2 paths relative to the cgroup root.
///
/// This is deliberately conservative: anything it is not sure about is
/// refused, and the caller falls back to the process group.
pub fn classify(candidate: &str, own: &str) -> Verdict {
    let candidate = candidate.trim().trim_end_matches('/');
    let own = own.trim().trim_end_matches('/');

    if candidate.is_empty() || candidate == "/" {
        return Verdict::Refused("its processes are not tracked separately from the rest of the session");
    }

    // Killing our own cgroup kills the compositor.
    if candidate == own {
        return Verdict::Refused("it is running inside BitUI's own process tree");
    }

    // Killing an ancestor of our own cgroup takes the compositor, and usually
    // the whole session, with it.
    if is_ancestor_of(candidate, own) {
        return Verdict::Refused("the group it belongs to contains BitUI itself");
    }

    // The target must be a leaf unit — a scope or a service. A bare slice is
    // a container for many applications.
    let last = candidate.rsplit('/').next().unwrap_or("");
    if !(last.ends_with(".scope") || last.ends_with(".service")) {
        return Verdict::Refused("its processes are grouped together with other applications");
    }

    for forbidden in NEVER_KILL {
        if last == *forbidden || last.starts_with(forbidden) {
            return Verdict::Refused("it is part of the login session itself");
        }
    }

    Verdict::Safe
}

/// Is `maybe_ancestor` an ancestor of (or equal to) `path`?
fn is_ancestor_of(maybe_ancestor: &str, path: &str) -> bool {
    if maybe_ancestor == path {
        return true;
    }
    path.strip_prefix(maybe_ancestor)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// Pull the cgroup v2 path out of the contents of `/proc/<pid>/cgroup`.
///
/// On a unified (cgroup v2) hierarchy the file holds a single line of the form
/// `0::/user.slice/...`. A v1 system has several lines with controller names;
/// BitUI only supports v2 here and says so rather than guessing.
pub fn parse_cgroup_file(contents: &str) -> Option<String> {
    for line in contents.lines() {
        let mut parts = line.splitn(3, ':');
        let hierarchy = parts.next()?;
        let controllers = parts.next()?;
        let path = parts.next()?;
        // The unified hierarchy is id 0 with no controllers.
        if hierarchy == "0" && controllers.is_empty() {
            return Some(path.to_owned());
        }
    }
    None
}

/// Read a process's cgroup v2 path.
pub fn cgroup_of(pid: u32) -> Option<String> {
    let contents = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    parse_cgroup_file(&contents)
}

/// Work out what force-killing this client should target.
///
/// Falls back from cgroup to process group to the single process, and never
/// the other way: a narrower kill that leaves a helper process behind is a bug
/// worth reporting, while a wider one can end the user's session.
pub fn resolve_target(pid: u32) -> (KillTarget, Option<&'static str>) {
    let own_cgroup = cgroup_of(std::process::id()).unwrap_or_default();
    let own_pgid = process_group_of(std::process::id());

    if let Some(candidate) = cgroup_of(pid) {
        match classify(&candidate, &own_cgroup) {
            Verdict::Safe => {
                return (KillTarget::Cgroup(PathBuf::from(candidate)), None);
            }
            Verdict::Refused(reason) => {
                // Fall through to the process group, and tell the caller why
                // so the confirmation dialog can be honest about it.
                return (process_group_target(pid, own_pgid), Some(reason));
            }
        }
    }

    (
        process_group_target(pid, own_pgid),
        Some("BitUI cannot tell which other processes belong to it"),
    )
}

/// The process-group fallback, refusing the compositor's *own* group.
///
/// This is the hole that makes the fallback dangerous. A client the compositor
/// spawned without `setsid` inherits the compositor's process group, so
/// signalling "the client's group" would signal the compositor, its session
/// and every other application it started. The launcher puts each application
/// in its own session ([`crate::process::spawn_detached`]), but a client can
/// also arrive from outside, and a single missing `setsid` must not be able to
/// end the session. So the group is only used when it is demonstrably not
/// ours, and otherwise the kill narrows to the one process.
pub fn process_group_target(pid: u32, own_pgid: Option<u32>) -> KillTarget {
    match process_group_of(pid) {
        Some(pgid) if Some(pgid) != own_pgid => KillTarget::ProcessGroup(pgid),
        _ => KillTarget::Process(pid),
    }
}

/// Field 5 of `/proc/<pid>/stat` is the process group id. The comm field can
/// contain spaces and parentheses, so parse after the final `)`.
pub fn process_group_of(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_pgid(&stat)
}

/// Extract the process group id from `/proc/<pid>/stat` contents.
pub fn parse_pgid(stat: &str) -> Option<u32> {
    let after_comm = stat.rfind(')')?;
    // After "pid (comm)" come: state, ppid, pgrp, ...
    let rest = stat.get(after_comm + 1..)?;
    let mut fields = rest.split_whitespace();
    let _state = fields.next()?;
    let _ppid = fields.next()?;
    fields.next()?.parse().ok()
}

/// Every pid in a cgroup, read from its `cgroup.procs`.
pub fn pids_in_cgroup(cgroup: &Path) -> Vec<u32> {
    let relative = cgroup.strip_prefix("/").unwrap_or(cgroup);
    let procs = Path::new("/sys/fs/cgroup").join(relative).join("cgroup.procs");
    let Ok(contents) = std::fs::read_to_string(&procs) else {
        return Vec::new();
    };
    contents
        .lines()
        .filter_map(|line| line.trim().parse().ok())
        .collect()
}

/// Build the `systemd-run` arguments that launch a command inside its own
/// transient scope.
///
/// A scope (rather than a service) is used because the processes are started
/// by us and then *moved into* the unit, which keeps the application a child
/// of the session and means it inherits our environment.
pub fn scope_launch_args(unit_name: &str, command: &[String]) -> Vec<String> {
    let mut args = vec![
        "--user".to_owned(),
        "--scope".to_owned(),
        format!("--unit={unit_name}"),
        // Do not keep a failed scope around; BitUI has no use for the record.
        "--collect".to_owned(),
        "--quiet".to_owned(),
        "--".to_owned(),
    ];
    args.extend(command.iter().cloned());
    args
}

/// A systemd unit name for an application BitUI launches.
///
/// systemd unit names allow only a restricted character set, so anything else
/// is replaced. The counter keeps names unique when the same application is
/// launched twice.
///
/// The compositor's own pid is in the name too, and it has to be. The
/// counter restarts at one every time the compositor does, so without it
/// the second session's first `bitui-terminal` asks for the same scope
/// name the first session's did. A scope that has exited is still *loaded*
/// for a while, and `systemd-run` refuses a name that is — so the
/// application silently never starts, with the refusal going to the
/// compositor's log where nobody is looking. It presents as "the terminal
/// opens the first time and never again".
pub fn scope_unit_name(app_id: &str, counter: u64) -> String {
    let slug: String = app_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug.trim_matches('-');
    let slug = if slug.is_empty() { "app" } else { slug };
    // Unit names are limited to 255 bytes including the suffix; keep well under.
    let slug: String = slug.chars().take(120).collect();
    let session = std::process::id();
    format!("app-bitui-{slug}-{session}-{counter}.scope")
}

/// How long to wait between SIGTERM and SIGKILL.
#[allow(dead_code)]
pub const DEFAULT_GRACE: Duration = Duration::from_millis(2000);

/// Split a command line on whitespace, honouring single and double quotes so
/// a `.desktop` `Exec=` line with a quoted path still works.
///
/// Deliberately not a shell: no variable expansion, no globbing, no operators.
/// A desktop launcher that invokes a shell to start an application inherits
/// every quoting bug the shell has.
pub fn split_command(command: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;

    for c in command.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => current.push(c),
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started {
                    parts.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            None => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        parts.push(current);
    }
    parts
}

/// What a launch produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launched {
    /// The pid BitUI spawned. With a transient scope this is `systemd-run`,
    /// not the application — which is fine, because force-kill resolves the
    /// target from the *client's* own pid at the time it is pressed, never
    /// from a pid remembered at launch.
    pub pid: u32,
    /// The scope unit the application was placed in, when one was created.
    pub scope: Option<String>,
}

/// Is `systemd-run` usable for launching applications?
///
/// Both the binary and a reachable user manager are required. Checking up
/// front means the fallback is chosen once, rather than after every launch
/// has already failed.
pub fn transient_scopes_available() -> bool {
    if std::env::var_os("XDG_RUNTIME_DIR").is_none() {
        return false;
    }
    binary_in_path("systemd-run").is_some()
}

/// Find an executable on `PATH`. Returns `None` for a bare name that is not
/// on the path, and the path itself when the name already contains a `/`.
pub fn binary_in_path(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let path = PathBuf::from(name);
        return path.is_file().then_some(path);
    }
    let path_var = std::env::var_os("PATH")?;
    std::env::split_paths(&path_var)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

/// Start an application.
///
/// `unit_name` asks for a systemd transient scope; when it is `None`, or when
/// no user manager is reachable, the command is started directly instead.
/// Either way the child is given its **own session** with `setsid`, which is
/// what makes the process-group fallback in [`resolve_target`] safe: without
/// it the application would share the compositor's process group, and
/// force-killing "the application's group" would kill the desktop.
/// Environment that tells a toolkit not to draw its own window decorations.
///
/// BitUI refuses client-side decorations over `xdg-decoration` (see
/// `shell::decoration`), but a toolkit that has already decided to draw its
/// own chrome does not always ask. These are the switches those toolkits
/// actually read:
///
/// * `GTK_CSD=0` — GTK 3 stops drawing its own header bar and title bar.
///
/// **Firefox and its forks are deliberately not in this list.** Setting
/// `MOZ_GTK_TITLEBAR_DECORATION` makes them draw an imitation of a system
/// title bar — a strip with the window title centred in it — which on a
/// desktop that has no title bars at all is the worst possible outcome. Left
/// alone they put their tab strip at the top of the window and draw no title
/// bar, which is what BitUI wants: the three controls then float over the tab
/// strip, the way they do on the desktop this follows. A browser's internal
/// chrome is the browser's, and no compositor setting reaches it.
///
/// Set on every application BitUI launches, and overridable by the user's own
/// environment, because an application that genuinely needs its own chrome is
/// a bug report rather than something to make unfixable.
const DECORATION_ENV: [(&str, &str); 1] = [("GTK_CSD", "0")];

pub fn launch(
    command: &[String],
    unit_name: Option<&str>,
    env: &[(String, String)],
) -> std::io::Result<Launched> {
    use std::os::unix::process::CommandExt;

    if command.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "empty command",
        ));
    }

    let scope = unit_name.filter(|_| transient_scopes_available());
    let (program, args) = match scope {
        Some(unit) => (
            "systemd-run".to_owned(),
            scope_launch_args(unit, command),
        ),
        None => (command[0].clone(), command[1..].to_vec()),
    };

    let mut cmd = std::process::Command::new(&program);
    cmd.args(&args);
    for (key, value) in DECORATION_ENV {
        cmd.env(key, value);
    }
    // The caller's environment last, so a user who sets one of the variables
    // above in their own session wins over BitUI's default.
    for (key, value) in env {
        cmd.env(key, value);
    }
    // BitUI is a Wayland desktop. Leaving a stale DISPLAY in the environment
    // makes toolkits silently prefer X11 over the Wayland socket we just
    // handed them, and the window arrives through XWayland instead.
    cmd.env_remove("DISPLAY");

    // SAFETY: `setsid` is async-signal-safe and touches nothing but the
    // calling process's session id, which is exactly what is required of a
    // `pre_exec` hook between fork and exec.
    unsafe {
        cmd.pre_exec(|| {
            // Already a group leader is not a failure worth refusing a launch
            // over: it only means the child is its own group already.
            let _ = rustix::process::setsid();
            Ok(())
        });
    }

    let child = cmd.spawn()?;
    Ok(Launched {
        pid: child.id(),
        scope: scope.map(|s| s.to_owned()),
    })
}

#[cfg(test)]
mod launch_tests {
    use super::*;

    #[test]
    fn splits_a_plain_command() {
        assert_eq!(split_command("foot -e htop"), vec!["foot", "-e", "htop"]);
    }

    #[test]
    fn keeps_quoted_arguments_together() {
        assert_eq!(
            split_command("editor \"/home/a b/notes.txt\""),
            vec!["editor", "/home/a b/notes.txt"]
        );
        assert_eq!(
            split_command("sh 'one two' three"),
            vec!["sh", "one two", "three"]
        );
    }

    #[test]
    fn collapses_repeated_whitespace_and_ignores_the_edges() {
        assert_eq!(split_command("  a   b  "), vec!["a", "b"]);
        assert_eq!(split_command("   "), Vec::<String>::new());
        assert_eq!(split_command(""), Vec::<String>::new());
    }

    #[test]
    fn an_empty_quoted_argument_survives() {
        // `prog ""` must pass one empty argument, not drop it.
        assert_eq!(split_command("prog \"\""), vec!["prog", ""]);
    }

    #[test]
    fn a_bare_name_that_is_not_on_the_path_is_not_found() {
        assert!(binary_in_path("bitui-definitely-not-a-real-binary").is_none());
    }

    #[test]
    fn an_absolute_path_is_checked_directly() {
        assert!(binary_in_path("/proc/self/exe").is_some() || cfg!(not(target_os = "linux")));
        assert!(binary_in_path("/definitely/not/here").is_none());
    }
}

/// Send a signal to everything a [`KillTarget`] covers.
///
/// Returns how many processes were signalled. Errors on individual processes
/// are ignored on purpose: a process that has already exited is exactly the
/// outcome we wanted.
pub fn signal_target(target: &KillTarget, signal: Signal) -> usize {
    let pids: Vec<u32> = match target {
        KillTarget::Cgroup(path) => pids_in_cgroup(path),
        KillTarget::ProcessGroup(pgid) => {
            // Last line of defence. `resolve_target` already refuses our own
            // group, but signalling it here would take down the compositor and
            // every application it launched, so the check is repeated at the
            // point of no return rather than trusted to the caller.
            if process_group_of(std::process::id()) == Some(*pgid) {
                tracing::error!(
                    pgid,
                    "refusing to signal the compositor's own process group; \
                     the kill target was resolved wrongly"
                );
                return 0;
            }
            // Signalling the group is one call, and atomic enough.
            let pid = match Pid::from_raw(*pgid as i32) {
                Some(pid) => pid,
                None => return 0,
            };
            if rustix::process::kill_process_group(pid, signal).is_ok() {
                return 1;
            }
            return 0;
        }
        KillTarget::Process(pid) => vec![*pid],
    };

    let own = std::process::id();
    let mut signalled = 0;
    for pid in pids {
        // Never signal ourselves, whatever the cgroup said.
        if pid == own {
            tracing::error!(
                "refusing to signal the compositor's own pid; the kill target \
                 was resolved wrongly"
            );
            continue;
        }
        let Some(pid) = Pid::from_raw(pid as i32) else {
            continue;
        };
        if rustix::process::kill_process(pid, signal).is_ok() {
            signalled += 1;
        }
    }
    signalled
}

/// Are any processes in this target still alive?
///
/// For a process group this asks whether the *group* still has members, not
/// whether the leader is alive: a leader can exit while its children keep
/// running, which is exactly the background survival RED exists to prevent.
pub fn target_is_alive(target: &KillTarget) -> bool {
    match target {
        KillTarget::Cgroup(path) => !pids_in_cgroup(path).is_empty(),
        KillTarget::ProcessGroup(pgid) => !pids_in_process_group(*pgid).is_empty(),
        KillTarget::Process(pid) => Path::new(&format!("/proc/{pid}")).exists(),
    }
}

/// Every pid whose process group is `pgid`, by scanning `/proc`.
///
/// There is no cheaper way: the kernel exposes no reverse index from group to
/// members. This runs once per force-kill, not per frame.
pub fn pids_in_process_group(pgid: u32) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut pids = Vec::new();
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        if process_group_of(pid) == Some(pgid) {
            pids.push(pid);
        }
    }
    pids
}

/// Describe a target for a confirmation dialog or a log line.
/// The same scope, in words aimed at the person about to confirm it.
///
/// [`describe`] names units and process-group ids, which is what a log needs
/// and the opposite of what a dialog needs. This one says how much is about
/// to be terminated and nothing else.
pub fn describe_for_user(target: &KillTarget) -> String {
    let plural = |count: usize, started_by_it: bool| match (count, started_by_it) {
        (0 | 1, _) => "this application's process".to_owned(),
        (n, false) => format!("all {n} of this application's processes"),
        (n, true) => format!("all {n} processes it started"),
    };
    match target {
        KillTarget::Cgroup(path) => plural(pids_in_cgroup(path).len(), false),
        KillTarget::ProcessGroup(pgid) => plural(pids_in_process_group(*pgid).len(), true),
        KillTarget::Process(_) => "this application's process".to_owned(),
    }
}

pub fn describe(target: &KillTarget) -> String {
    match target {
        KillTarget::Cgroup(path) => {
            let count = pids_in_cgroup(path).len();
            let unit = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| path.display().to_string());
            format!("{count} process(es) in {unit}")
        }
        KillTarget::ProcessGroup(pgid) => {
            let count = pids_in_process_group(*pgid).len();
            format!("{count} process(es) in process group {pgid}")
        }
        KillTarget::Process(pid) => format!("process {pid}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: &str = "/user.slice/user-1000.slice/user@1000.service/session.slice/bitui.service";

    #[test]
    fn accepts_an_application_scope() {
        let candidate =
            "/user.slice/user-1000.slice/user@1000.service/app.slice/app-bitui-firefox-12.scope";
        assert_eq!(classify(candidate, OWN), Verdict::Safe);
    }

    #[test]
    fn accepts_a_plain_app_service() {
        let candidate =
            "/user.slice/user-1000.slice/user@1000.service/app.slice/app-org.kde.konsole.service";
        assert_eq!(classify(candidate, OWN), Verdict::Safe);
    }

    #[test]
    fn refuses_the_compositors_own_cgroup() {
        assert!(matches!(classify(OWN, OWN), Verdict::Refused(_)));
    }

    #[test]
    fn refuses_any_ancestor_of_the_compositor() {
        // Each of these contains the compositor; killing one takes BitUI down
        // and, higher up, the user's whole session.
        for ancestor in [
            "/user.slice",
            "/user.slice/user-1000.slice",
            "/user.slice/user-1000.slice/user@1000.service",
            "/user.slice/user-1000.slice/user@1000.service/session.slice",
        ] {
            assert!(
                matches!(classify(ancestor, OWN), Verdict::Refused(_)),
                "{ancestor} must be refused"
            );
        }
    }

    #[test]
    fn refuses_bare_slices() {
        for slice in [
            "/user.slice/user-1000.slice/user@1000.service/app.slice",
            "/system.slice",
            "/machine.slice",
        ] {
            assert!(
                matches!(classify(slice, OWN), Verdict::Refused(_)),
                "{slice} is a container for many apps and must be refused"
            );
        }
    }

    #[test]
    fn refuses_the_session_and_user_manager_units() {
        for unit in [
            "/user.slice/user-1000.slice/session-2.scope",
            "/user.slice/user-1000.slice/user@1000.service",
            "/init.scope",
            "/system.slice/systemd-logind.service",
        ] {
            assert!(
                matches!(classify(unit, OWN), Verdict::Refused(_)),
                "{unit} must be refused"
            );
        }
    }

    #[test]
    fn refuses_the_root() {
        assert!(matches!(classify("/", OWN), Verdict::Refused(_)));
        assert!(matches!(classify("", OWN), Verdict::Refused(_)));
    }

    #[test]
    fn a_sibling_scope_is_safe_even_though_it_shares_ancestors() {
        // The common case: BitUI in session.slice, the app in app.slice.
        let candidate =
            "/user.slice/user-1000.slice/user@1000.service/app.slice/app-chromium-99.scope";
        assert_eq!(classify(candidate, OWN), Verdict::Safe);
    }

    #[test]
    fn nested_scopes_under_an_app_are_safe() {
        // konsole puts each tab in its own nested scope.
        let candidate = "/user.slice/user-1000.slice/user@1000.service/app.slice/\
                         app-org.kde.konsole-2412.scope/main.scope";
        assert_eq!(classify(candidate, OWN), Verdict::Safe);
    }

    #[test]
    fn trailing_slashes_do_not_change_the_verdict() {
        assert!(matches!(
            classify(&format!("{OWN}/"), OWN),
            Verdict::Refused(_)
        ));
    }

    #[test]
    fn parses_a_unified_cgroup_file() {
        let contents = "0::/user.slice/user-1000.slice/app.slice/app-foo-1.scope\n";
        assert_eq!(
            parse_cgroup_file(contents).as_deref(),
            Some("/user.slice/user-1000.slice/app.slice/app-foo-1.scope")
        );
    }

    #[test]
    fn ignores_cgroup_v1_lines() {
        // A hybrid system lists v1 controllers too; only the unified line is
        // meaningful to us.
        let contents = "12:pids:/user.slice\n\
                        1:name=systemd:/user.slice/session-1.scope\n\
                        0::/user.slice/app.slice/app-foo-1.scope\n";
        assert_eq!(
            parse_cgroup_file(contents).as_deref(),
            Some("/user.slice/app.slice/app-foo-1.scope")
        );
    }

    #[test]
    fn returns_none_for_a_v1_only_system() {
        let contents = "12:pids:/user.slice\n1:name=systemd:/user.slice\n";
        assert_eq!(parse_cgroup_file(contents), None);
    }

    #[test]
    fn parses_pgid_even_when_the_command_name_contains_spaces_and_parens() {
        // This is the classic /proc/<pid>/stat parsing trap.
        let stat = "1234 (my app (weird)) S 1 4321 4321 0 -1 4194304 0 0";
        assert_eq!(parse_pgid(stat), Some(4321));
    }

    #[test]
    fn parses_an_ordinary_stat_line() {
        let stat = "2412 (konsole) S 2400 2412 2412 0 -1 4194560 12345 0";
        assert_eq!(parse_pgid(stat), Some(2412));
    }

    #[test]
    fn unit_names_are_sanitised() {
        let session = std::process::id();
        assert_eq!(
            scope_unit_name("org.kde.konsole", 7),
            format!("app-bitui-org.kde.konsole-{session}-7.scope")
        );
        assert_eq!(
            scope_unit_name("weird name/with slashes", 1),
            format!("app-bitui-weird-name-with-slashes-{session}-1.scope")
        );
        assert_eq!(
            scope_unit_name("", 3),
            format!("app-bitui-app-{session}-3.scope")
        );
        assert_eq!(
            scope_unit_name("---", 4),
            format!("app-bitui-app-{session}-4.scope")
        );
    }

    /// Two sessions must not ask systemd for the same scope name. They
    /// used to: the counter restarts with the compositor, so the second
    /// session's first launch collided with the first session's, systemd
    /// refused it, and the application simply never appeared.
    #[test]
    fn a_unit_name_is_unique_to_the_session_that_asked_for_it() {
        let name = scope_unit_name("bitui-terminal", 1);
        assert!(
            name.contains(&std::process::id().to_string()),
            "{name} does not identify the session, so two runs would collide"
        );
    }

    #[test]
    fn unit_names_stay_within_systemds_limit() {
        let name = scope_unit_name(&"x".repeat(500), 1);
        assert!(name.len() < 200, "unit name too long: {}", name.len());
        assert!(name.ends_with(".scope"));
    }

    #[test]
    fn launch_args_put_the_command_after_a_separator() {
        let args = scope_launch_args(
            "app-bitui-foo-1.scope",
            &["foo".to_owned(), "--flag".to_owned()],
        );
        let separator = args.iter().position(|a| a == "--").unwrap();
        assert_eq!(&args[separator + 1..], &["foo", "--flag"]);
        assert!(args.contains(&"--user".to_owned()));
        assert!(args.contains(&"--scope".to_owned()));
    }

    #[test]
    fn resolving_our_own_pid_never_targets_our_own_cgroup() {
        // The real safety property, against the live system: asking to kill
        // the compositor's own pid must not come back with a cgroup.
        let (target, reason) = resolve_target(std::process::id());
        assert!(
            !matches!(target, KillTarget::Cgroup(_)),
            "resolving our own pid produced a cgroup target: {target:?}"
        );
        assert!(reason.is_some(), "a fallback must explain itself");
    }

    #[test]
    fn resolving_our_own_pid_never_targets_our_own_process_group() {
        // The second half of the same property, and the more dangerous one:
        // our own process group contains the compositor *and* every
        // application it launched. The fallback must narrow to one process
        // instead.
        let (target, _) = resolve_target(std::process::id());
        let own_pgid = process_group_of(std::process::id());
        assert_ne!(
            target,
            KillTarget::ProcessGroup(own_pgid.expect("we have a process group")),
            "resolving our own pid produced our own process group"
        );
        assert_eq!(target, KillTarget::Process(std::process::id()));
    }

    #[test]
    fn the_process_group_fallback_refuses_our_own_group() {
        // A client the compositor spawned without `setsid` reports *our*
        // process group. Killing it would kill the desktop, so the fallback
        // must narrow to the single process.
        assert_eq!(
            process_group_target(4321, Some(4321)),
            KillTarget::Process(4321)
        );
    }

    #[test]
    fn the_process_group_fallback_uses_a_group_that_is_not_ours() {
        // Our own pid is in its own group here only by coincidence of the
        // test runner, so use the live values rather than invented ones.
        let pid = std::process::id();
        let pgid = process_group_of(pid).expect("we have a process group");
        assert_eq!(
            process_group_target(pid, Some(pgid + 100_000)),
            KillTarget::ProcessGroup(pgid)
        );
    }

    #[test]
    fn signalling_our_own_process_group_is_refused_at_the_last_moment() {
        // `signal_target` repeats the check, because this is the call that
        // cannot be taken back. SIGCONT is used so that a regression here
        // fails the test rather than killing the test runner — the assertion
        // is on the refusal, not on the signal.
        let pgid = process_group_of(std::process::id()).expect("we have a process group");
        let signalled = signal_target(
            &KillTarget::ProcessGroup(pgid),
            rustix::process::Signal::Cont,
        );
        assert_eq!(
            signalled, 0,
            "the compositor's own process group was signalled"
        );
    }

    #[test]
    fn signalling_our_own_pid_is_refused_through_a_cgroup_target() {
        // A cgroup target that happens to contain the compositor must skip
        // our pid rather than signal it. Our own cgroup is the one case we
        // can check against the live system.
        let own = cgroup_of(std::process::id()).unwrap_or_default();
        if own.is_empty() {
            return; // no cgroup v2 on this machine; the unit tests above cover the logic
        }
        let target = KillTarget::Cgroup(PathBuf::from(own));
        let pids = pids_in_cgroup(match &target {
            KillTarget::Cgroup(p) => p,
            _ => unreachable!(),
        });
        if !pids.contains(&std::process::id()) {
            return; // cgroup.procs not readable here
        }
        let signalled = signal_target(&target, rustix::process::Signal::Cont);
        assert!(
            signalled < pids.len(),
            "every pid in our own cgroup was signalled, including ourselves"
        );
    }

    #[test]
    fn our_own_process_group_is_reported_as_alive() {
        // `target_is_alive` for a group must look for members, not just for
        // the leader: a leader can exit while its children keep running,
        // which is the background survival RED exists to prevent.
        let pgid = process_group_of(std::process::id()).expect("we have a process group");
        assert!(target_is_alive(&KillTarget::ProcessGroup(pgid)));
        assert!(!target_is_alive(&KillTarget::Process(0xffff_fff0)));
    }
}
