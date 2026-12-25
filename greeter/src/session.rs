//! Who can log in, and into what.
//!
//! Reading the accounts on the machine and the sessions installed on it.
//! Pure enough to test: everything here takes the file contents rather
//! than reading them itself.

/// A person who can log in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub name: String,
    /// Their real name, if they set one, otherwise their account name.
    pub display: String,
    pub shell: String,
}

/// The range of ids a real person's account gets, as
/// `/etc/login.defs` has it on every ordinary distribution. Outside it
/// are system accounts, which must never be offered: a login screen
/// listing `daemon` and `nobody` is a login screen nobody trusts.
const FIRST_HUMAN: u32 = 1000;
const LAST_HUMAN: u32 = 60000;

/// The people who can log in, from the contents of `/etc/passwd`.
pub fn users(passwd: &str) -> Vec<User> {
    let mut users: Vec<User> = passwd
        .lines()
        .filter_map(parse_passwd_line)
        .filter(|(_, uid, shell)| {
            (FIRST_HUMAN..=LAST_HUMAN).contains(uid)
                // An account with no shell cannot start a session, so
                // offering it is offering a login that cannot work.
                && !shell.ends_with("/nologin")
                && !shell.ends_with("/false")
        })
        .map(|(user, _, _)| user)
        .collect();
    users.sort_by(|a, b| a.name.cmp(&b.name));
    users.dedup_by(|a, b| a.name == b.name);
    users
}

fn parse_passwd_line(line: &str) -> Option<(User, u32, String)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let fields: Vec<&str> = line.split(':').collect();
    if fields.len() < 7 {
        return None;
    }
    let name = fields[0].to_owned();
    let uid: u32 = fields[2].parse().ok()?;
    // GECOS, whose first comma-separated part is the person's real name.
    let real = fields[4].split(',').next().unwrap_or("").trim().to_owned();
    let shell = fields[6].to_owned();
    let display = if real.is_empty() { name.clone() } else { real };
    Some((
        User {
            name,
            display,
            shell,
        },
        uid,
        shell_of(fields[6]),
    ))
}

fn shell_of(shell: &str) -> String {
    shell.to_owned()
}

/// A session that can be started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub name: String,
    pub command: Vec<String>,
}

/// Read a `.desktop` session file.
///
/// Only `Name` and `Exec` matter. An entry without an `Exec` is not a
/// session anyone can start, so it is dropped rather than offered.
pub fn parse_session(contents: &str, fallback_name: &str) -> Option<Session> {
    let mut name = None;
    let mut exec = None;
    let mut in_entry = false;
    for line in contents.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        // `Name[de]=` is a translation, and must not win over `Name=`.
        if let Some(value) = line.strip_prefix("Name=") {
            name = Some(value.trim().to_owned());
        } else if let Some(value) = line.strip_prefix("Exec=") {
            exec = Some(value.trim().to_owned());
        }
    }
    let exec = exec?;
    let command = split_exec(&exec);
    if command.is_empty() {
        return None;
    }
    Some(Session {
        name: name.unwrap_or_else(|| fallback_name.to_owned()),
        command,
    })
}

/// Split an `Exec=` line, dropping the `%f`-style field codes that mean
/// "a file to open" and mean nothing for a session.
fn split_exec(exec: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for c in exec.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => current.push(c),
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c.is_whitespace() => {
                if !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                }
            }
            None => current.push(c),
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts.retain(|part| {
        !(part.len() == 2 && part.starts_with('%'))
    });
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWD: &str = "\
root:x:0:0:root:/root:/bin/bash
bin:x:1:1::/:/usr/bin/nologin
daemon:x:2:2::/:/usr/bin/nologin
simon:x:1000:1000:Simon:/home/simon:/usr/bin/zsh
guest:x:1001:1001::/home/guest:/bin/bash
locked:x:1002:1002::/home/locked:/usr/bin/nologin
nobody:x:65534:65534:Nobody:/:/usr/bin/nologin
";

    /// System accounts must never be offered. A login screen listing
    /// `root`, `daemon` and `nobody` is both wrong and alarming.
    #[test]
    fn only_real_people_are_offered() {
        let names: Vec<String> = users(PASSWD).into_iter().map(|u| u.name).collect();
        assert_eq!(names, vec!["guest", "simon"]);
    }

    #[test]
    fn an_account_with_no_shell_cannot_log_in() {
        let names: Vec<String> = users(PASSWD).into_iter().map(|u| u.name).collect();
        assert!(!names.contains(&"locked".to_owned()));
    }

    /// The real name is shown when there is one, because that is what a
    /// person recognises as themselves.
    #[test]
    fn the_real_name_is_used_when_there_is_one() {
        let found = users(PASSWD);
        let simon = found.iter().find(|u| u.name == "simon").unwrap();
        assert_eq!(simon.display, "Simon");
        let guest = found.iter().find(|u| u.name == "guest").unwrap();
        assert_eq!(guest.display, "guest", "an empty GECOS should fall back");
    }

    #[test]
    fn rubbish_in_passwd_is_skipped_rather_than_fatal() {
        let found = users("not a passwd line\n\n#comment\nx:y\nsimon:x:1000:1000::/home/simon:/bin/sh\n");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "simon");
    }

    #[test]
    fn a_session_file_is_read() {
        let entry = "\
[Desktop Entry]
Name=BitUI
Comment=A desktop
Exec=/usr/local/bin/bitui-compositor
Type=Application
";
        let session = parse_session(entry, "fallback").unwrap();
        assert_eq!(session.name, "BitUI");
        assert_eq!(session.command, vec!["/usr/local/bin/bitui-compositor"]);
    }

    /// Only the `[Desktop Entry]` group counts. A `Name` in an action
    /// group further down must not override the real one.
    #[test]
    fn a_later_group_does_not_override_the_entry() {
        let entry = "\
[Desktop Entry]
Name=BitUI
Exec=bitui-compositor

[Desktop Action other]
Name=Something Else
Exec=something-else
";
        let session = parse_session(entry, "fallback").unwrap();
        assert_eq!(session.name, "BitUI");
        assert_eq!(session.command, vec!["bitui-compositor"]);
    }

    #[test]
    fn field_codes_and_quotes_are_handled() {
        let entry = "[Desktop Entry]\nName=X\nExec=\"/usr/bin/my wm\" --flag %f\n";
        let session = parse_session(entry, "fallback").unwrap();
        assert_eq!(session.command, vec!["/usr/bin/my wm", "--flag"]);
    }

    #[test]
    fn an_entry_with_nothing_to_run_is_not_a_session() {
        assert!(parse_session("[Desktop Entry]\nName=Broken\n", "x").is_none());
        assert!(parse_session("[Desktop Entry]\nName=Broken\nExec=\n", "x").is_none());
    }
}
