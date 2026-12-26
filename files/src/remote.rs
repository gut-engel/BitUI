//! Connecting to a server, so a remote folder opens like a local one.
//!
//! The approach is to mount, not to speak the protocols. Once
//! `sftp://someone@host/srv` is a directory under the cache, every
//! other part of this file manager — listing, copying, renaming,
//! packing — works on it unchanged, and none of them had to learn
//! what SFTP is. Writing an SFTP and an FTP client into the file
//! manager instead would be thousands of lines for a worse result.
//!
//! A password is never put in an argument. Arguments are world
//! readable through `/proc`, so anyone on the machine could read it
//! out of the process list. It goes in on standard input, which is
//! what both helpers support for exactly this reason.

use std::fmt;
use std::path::{Path, PathBuf};

/// Which protocol a place speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Sftp,
    Ftp,
}

impl Protocol {
    pub fn scheme(self) -> &'static str {
        match self {
            Protocol::Sftp => "sftp",
            Protocol::Ftp => "ftp",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Protocol::Sftp => "SFTP",
            Protocol::Ftp => "FTP",
        }
    }

    /// The default port, used when the address does not give one.
    pub fn port(self) -> u16 {
        match self {
            Protocol::Sftp => 22,
            Protocol::Ftp => 21,
        }
    }

    /// The program that mounts it.
    pub fn helper(self) -> &'static str {
        match self {
            Protocol::Sftp => "sshfs",
            Protocol::Ftp => "curlftpfs",
        }
    }
}

/// A server to connect to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub user: Option<String>,
    /// The directory on the server to open, "/" if not given.
    pub path: String,
}

impl fmt::Display for Server {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}://", self.protocol.scheme())?;
        if let Some(user) = &self.user {
            write!(f, "{user}@")?;
        }
        write!(f, "{}", self.host)?;
        if self.port != self.protocol.port() {
            write!(f, ":{}", self.port)?;
        }
        write!(f, "{}", self.path)
    }
}

/// What is wrong with an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bad {
    NoScheme,
    UnknownScheme(String),
    NoHost,
    BadPort(String),
}

impl Bad {
    pub fn message(&self) -> String {
        match self {
            Bad::NoScheme => "Start the address with sftp:// or ftp://".to_owned(),
            Bad::UnknownScheme(scheme) => {
                format!("{scheme} is not a kind of server this can open.")
            }
            Bad::NoHost => "The address needs a server name.".to_owned(),
            Bad::BadPort(port) => format!("{port} is not a port number."),
        }
    }
}

/// Read an address a person typed.
///
/// Deliberately strict about the scheme and forgiving about the
/// rest: a missing path is the root, a missing port is the usual
/// one, and a missing user means whatever `ssh` would use.
pub fn parse(address: &str) -> Result<Server, Bad> {
    let address = address.trim();
    let Some((scheme, rest)) = address.split_once("://") else {
        return Err(Bad::NoScheme);
    };
    let protocol = match scheme.to_ascii_lowercase().as_str() {
        "sftp" | "ssh" => Protocol::Sftp,
        "ftp" => Protocol::Ftp,
        other => return Err(Bad::UnknownScheme(other.to_owned())),
    };

    // The path starts at the first slash after the authority.
    let (authority, path) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "/"),
    };
    // The last `@` separates user from host, so a password or an
    // `@` in a username does not confuse it.
    let (user, hostport) = match authority.rsplit_once('@') {
        Some((user, host)) if !user.is_empty() => (Some(user.to_owned()), host),
        _ => (None, authority),
    };

    // A bracketed IPv6 literal keeps its colons.
    let (host, port) = if let Some(end) = hostport.strip_prefix('[').and_then(|r| r.find(']')) {
        let host = &hostport[1..=end];
        let remainder = &hostport[end + 2..];
        match remainder.strip_prefix(':') {
            Some(port) => (host, Some(port)),
            None => (host, None),
        }
    } else {
        match hostport.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (hostport, None),
        }
    };

    if host.is_empty() {
        return Err(Bad::NoHost);
    }
    let port = match port {
        None => protocol.port(),
        Some(text) => text
            .parse::<u16>()
            .ok()
            .filter(|port| *port > 0)
            .ok_or_else(|| Bad::BadPort(text.to_owned()))?,
    };

    Ok(Server {
        protocol,
        host: host.to_owned(),
        port,
        user,
        path: if path.is_empty() {
            "/".to_owned()
        } else {
            path.to_owned()
        },
    })
}

/// Where mounts are put.
///
/// Under the cache directory, because a mount point is not data: if
/// it is lost, the only cost is that the next connection makes it
/// again.
pub fn mount_root() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(base.join("bitui-files/mounts"))
}

/// The directory name for a server.
///
/// Readable, and made only of characters that are safe in a path,
/// so a hostile hostname cannot climb out of the mount root.
pub fn mount_name(server: &Server) -> String {
    let mut name = String::new();
    name.push_str(server.protocol.scheme());
    name.push('-');
    if let Some(user) = &server.user {
        push_safe(&mut name, user);
        name.push('@');
    }
    push_safe(&mut name, &server.host);
    if server.port != server.protocol.port() {
        name.push('-');
        name.push_str(&server.port.to_string());
    }
    name
}

fn push_safe(into: &mut String, text: &str) {
    for ch in text.chars() {
        let plain = ch.is_ascii_alphanumeric() || ch == '.' || ch == '-' || ch == '_';
        // Two dots in a row would read as a step up a directory.
        // The prefix means it could not actually escape today, but
        // a rule that holds on its own survives the prefix being
        // changed by someone who did not know it was load-bearing.
        let doubled_dot = ch == '.' && into.ends_with('.');
        if plain && !doubled_dot {
            into.push(ch);
        } else {
            into.push('_');
        }
    }
}

/// A command to run, and whether a password should be fed to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    pub program: String,
    pub args: Vec<String>,
    /// Where it will be mounted.
    pub at: PathBuf,
    /// Whether the helper has been told to read a password from
    /// standard input. The password itself is never in `args`.
    pub wants_password: bool,
}

/// Build the command that mounts `server` at `at`.
///
/// `at` must exist and be empty. With no password, the helper is
/// left to its own devices — an ssh key or an agent, which is how
/// most SFTP connections work and the only way that does not put a
/// secret anywhere.
pub fn mount(server: &Server, at: &Path, with_password: bool) -> Mount {
    let target = at.to_string_lossy().into_owned();
    match server.protocol {
        Protocol::Sftp => {
            let mut remote = String::new();
            if let Some(user) = &server.user {
                remote.push_str(user);
                remote.push('@');
            }
            remote.push_str(&server.host);
            remote.push(':');
            remote.push_str(&server.path);

            let mut args = vec![remote, target];
            args.push("-p".to_owned());
            args.push(server.port.to_string());
            // Reconnect and keep alive, or the mount becomes a
            // directory that hangs forever after a dropped link.
            args.push("-o".to_owned());
            args.push("reconnect,ServerAliveInterval=15,ServerAliveCountMax=3".to_owned());
            if with_password {
                args.push("-o".to_owned());
                args.push("password_stdin".to_owned());
            }
            Mount {
                program: "sshfs".to_owned(),
                args,
                at: at.to_path_buf(),
                wants_password: with_password,
            }
        }
        Protocol::Ftp => {
            let mut url = format!("ftp://{}:{}", server.host, server.port);
            url.push_str(&server.path);
            let mut args = vec![url, target];
            if let Some(user) = &server.user {
                args.push("-o".to_owned());
                // curlftpfs takes `user=name:password`; with no
                // password after the colon it asks on standard
                // input, which is where it stays out of the process
                // list.
                args.push(format!("user={user}"));
            }
            Mount {
                program: "curlftpfs".to_owned(),
                args,
                at: at.to_path_buf(),
                wants_password: with_password,
            }
        }
    }
}

/// The command that unmounts a directory.
///
/// `fusermount3 -u` is the right one for a FUSE mount by an ordinary
/// user: `umount` would need root for the same job.
pub fn unmount(at: &Path) -> (String, Vec<String>) {
    (
        "fusermount3".to_owned(),
        vec!["-u".to_owned(), at.to_string_lossy().into_owned()],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(address: &str) -> Server {
        parse(address).unwrap_or_else(|bad| panic!("{address}: {}", bad.message()))
    }

    #[test]
    fn a_plain_address_gives_the_usual_port_and_the_root() {
        let server = parsed("sftp://files.example.com");
        assert_eq!(server.protocol, Protocol::Sftp);
        assert_eq!(server.host, "files.example.com");
        assert_eq!(server.port, 22);
        assert_eq!(server.user, None);
        assert_eq!(server.path, "/");

        assert_eq!(parsed("ftp://files.example.com").port, 21);
    }

    #[test]
    fn a_user_a_port_and_a_path_are_all_read() {
        let server = parsed("sftp://someone@files.example.com:2222/srv/data");
        assert_eq!(server.user.as_deref(), Some("someone"));
        assert_eq!(server.host, "files.example.com");
        assert_eq!(server.port, 2222);
        assert_eq!(server.path, "/srv/data");
    }

    #[test]
    fn an_ipv6_literal_keeps_its_colons() {
        let server = parsed("sftp://[2001:db8::1]:2222/data");
        assert_eq!(server.host, "2001:db8::1");
        assert_eq!(server.port, 2222);
        assert_eq!(server.path, "/data");

        let no_port = parsed("sftp://[2001:db8::1]/data");
        assert_eq!(no_port.host, "2001:db8::1");
        assert_eq!(no_port.port, 22);
    }

    #[test]
    fn a_bad_address_says_what_is_wrong_with_it() {
        assert_eq!(parse("files.example.com"), Err(Bad::NoScheme));
        assert_eq!(
            parse("http://files.example.com"),
            Err(Bad::UnknownScheme("http".to_owned()))
        );
        assert_eq!(parse("sftp://"), Err(Bad::NoHost));
        assert_eq!(
            parse("sftp://host:nonsense"),
            Err(Bad::BadPort("nonsense".to_owned()))
        );
        assert_eq!(
            parse("sftp://host:99999"),
            Err(Bad::BadPort("99999".to_owned()))
        );
        // Every one says something a person can act on.
        for bad in [
            Bad::NoScheme,
            Bad::UnknownScheme("x".into()),
            Bad::NoHost,
            Bad::BadPort("x".into()),
        ] {
            assert!(!bad.message().is_empty());
        }
    }

    #[test]
    fn an_address_survives_a_round_trip() {
        for address in [
            "sftp://files.example.com/",
            "sftp://someone@files.example.com/srv/data",
            "sftp://someone@files.example.com:2222/srv",
            "ftp://ftp.example.com/pub",
        ] {
            assert_eq!(parsed(address).to_string(), address, "for {address}");
        }
    }

    #[test]
    fn a_mount_name_is_readable_and_cannot_climb_out_of_its_folder() {
        let server = parsed("sftp://someone@files.example.com/srv");
        assert_eq!(mount_name(&server), "sftp-someone@files.example.com");

        // A hostname full of path characters becomes one harmless
        // directory name.
        let nasty = Server {
            protocol: Protocol::Sftp,
            host: "../../etc/passwd".to_owned(),
            port: 22,
            user: Some("a/b".to_owned()),
            path: "/".to_owned(),
        };
        let name = mount_name(&nasty);
        assert!(!name.contains('/'), "a slash would escape: {name}");
        assert!(!name.contains(".."), "a parent step would escape: {name}");
        assert_eq!(
            Path::new("/root").join(&name).parent().unwrap(),
            Path::new("/root"),
            "the mount must stay directly under the root"
        );
    }

    #[test]
    fn a_port_only_appears_in_the_name_when_it_is_unusual() {
        assert!(!mount_name(&parsed("sftp://host")).contains("22"));
        assert!(mount_name(&parsed("sftp://host:2222")).contains("2222"));
    }

    #[test]
    fn a_password_never_reaches_the_argument_list() {
        let server = parsed("sftp://someone@files.example.com/srv");
        let command = mount(&server, Path::new("/tmp/mnt"), true);
        assert!(command.wants_password);
        // `password_stdin` tells sshfs to read it; the secret
        // itself is not here, because anyone could read these out
        // of /proc.
        assert!(command.args.contains(&"password_stdin".to_owned()));
        for arg in &command.args {
            assert!(
                !arg.contains("hunter2") && !arg.to_lowercase().contains("password="),
                "a secret appeared in the arguments: {arg}"
            );
        }
    }

    #[test]
    fn an_sftp_mount_names_the_remote_path_and_the_port() {
        let server = parsed("sftp://someone@files.example.com:2222/srv/data");
        let command = mount(&server, Path::new("/tmp/mnt"), false);
        assert_eq!(command.program, "sshfs");
        assert_eq!(command.args[0], "someone@files.example.com:/srv/data");
        assert_eq!(command.args[1], "/tmp/mnt");
        let port_at = command.args.iter().position(|a| a == "-p").unwrap();
        assert_eq!(command.args[port_at + 1], "2222");
        assert!(!command.wants_password);
        // A dropped connection has to recover, or the mount hangs.
        assert!(command.args.iter().any(|a| a.contains("reconnect")));
    }

    #[test]
    fn an_ftp_mount_builds_a_url_for_the_helper() {
        let server = parsed("ftp://someone@ftp.example.com/pub");
        let command = mount(&server, Path::new("/tmp/mnt"), false);
        assert_eq!(command.program, "curlftpfs");
        assert_eq!(command.args[0], "ftp://ftp.example.com:21/pub");
        assert!(command.args.contains(&"user=someone".to_owned()));
        // The user goes in an option, not in the URL, so it cannot
        // be mistaken for part of the host.
        assert!(!command.args[0].contains("someone"));
    }

    #[test]
    fn unmounting_uses_the_one_an_ordinary_user_can_run() {
        let (program, args) = unmount(Path::new("/tmp/mnt"));
        assert_eq!(program, "fusermount3");
        assert_eq!(args, vec!["-u".to_owned(), "/tmp/mnt".to_owned()]);
    }
}
