//! Talking to greetd.
//!
//! BitUI does not authenticate anyone itself. Checking a password means
//! PAM, and PAM means running as root: a login screen that gets that
//! wrong is not a bug, it is a way into the machine. greetd is a small
//! daemon built for exactly this — it owns the PAM conversation and
//! starts the session — and a greeter is an unprivileged program that
//! talks to it over a socket. This is that conversation.
//!
//! The protocol is a four-byte native-endian length followed by JSON.
//! See <https://man.sr.ht/~kennylevinsen/greetd/protocol.md>.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

use serde::{Deserialize, Serialize};

/// What the greeter sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    CreateSession { username: String },
    PostAuthMessageResponse { response: Option<String> },
    StartSession { cmd: Vec<String>, env: Vec<String> },
    CancelSession,
}

/// What kind of answer greetd is asking for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMessageType {
    Visible,
    Secret,
    Info,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorType {
    AuthError,
    Error,
}

/// What greetd sends back.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    Success,
    Error {
        error_type: ErrorType,
        description: String,
    },
    AuthMessage {
        auth_message_type: AuthMessageType,
        auth_message: String,
    },
}

/// A connection to greetd.
pub struct Greetd {
    socket: UnixStream,
}

impl Greetd {
    /// Connect to wherever greetd put its socket.
    ///
    /// greetd sets `GREETD_SOCK` in the greeter's environment; there is
    /// no default path to fall back to, and guessing one would only turn
    /// a clear failure into a confusing one.
    pub fn connect() -> std::io::Result<Greetd> {
        let path = std::env::var("GREETD_SOCK").map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "GREETD_SOCK is not set, so this is not running as a greetd greeter",
            )
        })?;
        Ok(Greetd {
            socket: UnixStream::connect(path)?,
        })
    }

    /// Wrap a socket that is already open. Only the tests need this:
    /// they talk to a fake greetd over a socket pair, which is the only
    /// way to exercise the conversation without a login daemon.
    #[cfg(test)]
    pub fn from_stream(socket: UnixStream) -> Greetd {
        Greetd { socket }
    }

    /// Send a request and wait for the one answer it gets.
    pub fn ask(&mut self, request: &Request) -> std::io::Result<Response> {
        write_message(&mut self.socket, request)?;
        read_message(&mut self.socket)
    }
}

pub fn write_message<W: Write>(out: &mut W, request: &Request) -> std::io::Result<()> {
    let body = serde_json::to_vec(request)?;
    // Native endian, which is what the protocol specifies — not network
    // order. The socket never leaves the machine.
    out.write_all(&(body.len() as u32).to_ne_bytes())?;
    out.write_all(&body)?;
    out.flush()
}

pub fn read_message<R: Read>(input: &mut R) -> std::io::Result<Response> {
    let mut length = [0u8; 4];
    input.read_exact(&mut length)?;
    let length = u32::from_ne_bytes(length) as usize;
    // A length this large is a desynchronised stream, not a real message.
    // Allocating on it would be the bug rather than the symptom.
    if length > 1 << 20 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("greetd sent a {length} byte message, which cannot be right"),
        ));
    }
    let mut body = vec![0u8; length];
    input.read_exact(&mut body)?;
    serde_json::from_slice(&body).map_err(|error| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("greetd sent something unreadable: {error}"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn framed(json: &str) -> Vec<u8> {
        let mut out = (json.len() as u32).to_ne_bytes().to_vec();
        out.extend_from_slice(json.as_bytes());
        out
    }

    #[test]
    fn a_request_goes_out_length_prefixed() {
        let mut out = Vec::new();
        write_message(
            &mut out,
            &Request::CreateSession {
                username: "simon".to_owned(),
            },
        )
        .unwrap();
        let length = u32::from_ne_bytes(out[..4].try_into().unwrap()) as usize;
        assert_eq!(length, out.len() - 4, "the length does not match the body");
        let body = std::str::from_utf8(&out[4..]).unwrap();
        assert!(body.contains("\"type\":\"create_session\""), "{body}");
        assert!(body.contains("\"username\":\"simon\""), "{body}");
    }

    /// A password is JSON, so a password containing a quote or a
    /// backslash has to survive being one. Building this string by hand
    /// is how a login screen rejects a correct password — or worse,
    /// sends a different one than was typed.
    #[test]
    fn an_awkward_password_survives_being_encoded() {
        let nasty = "a\"b\\c\nd\te€\u{7f}";
        let mut out = Vec::new();
        write_message(
            &mut out,
            &Request::PostAuthMessageResponse {
                response: Some(nasty.to_owned()),
            },
        )
        .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&out[4..]).unwrap();
        assert_eq!(body["response"], nasty, "the password was mangled on the way out");
    }

    #[test]
    fn the_three_answers_are_all_understood() {
        let mut success = Cursor::new(framed(r#"{"type":"success"}"#));
        assert_eq!(read_message(&mut success).unwrap(), Response::Success);

        let mut asked = Cursor::new(framed(
            r#"{"type":"auth_message","auth_message_type":"secret","auth_message":"Password: "}"#,
        ));
        assert_eq!(
            read_message(&mut asked).unwrap(),
            Response::AuthMessage {
                auth_message_type: AuthMessageType::Secret,
                auth_message: "Password: ".to_owned(),
            }
        );

        let mut refused = Cursor::new(framed(
            r#"{"type":"error","error_type":"auth_error","description":"nope"}"#,
        ));
        assert_eq!(
            read_message(&mut refused).unwrap(),
            Response::Error {
                error_type: ErrorType::AuthError,
                description: "nope".to_owned(),
            }
        );
    }

    /// A desynchronised stream must fail rather than try to allocate
    /// four gigabytes.
    #[test]
    fn an_absurd_length_is_refused_rather_than_allocated() {
        let mut nonsense = Cursor::new(u32::MAX.to_ne_bytes().to_vec());
        let error = read_message(&mut nonsense).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_truncated_message_is_an_error_not_a_hang() {
        let mut short = Cursor::new(framed(r#"{"type":"suc"#));
        assert!(read_message(&mut short).is_err());
    }

    /// The whole conversation, against a greetd that behaves.
    #[test]
    fn a_full_login_conversation_works() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            let mut theirs = theirs;
            let mut seen: Vec<serde_json::Value> = Vec::new();
            for answer in [
                r#"{"type":"auth_message","auth_message_type":"secret","auth_message":"Password:"}"#,
                r#"{"type":"success"}"#,
                r#"{"type":"success"}"#,
            ] {
                let mut length = [0u8; 4];
                theirs.read_exact(&mut length).unwrap();
                let mut body = vec![0u8; u32::from_ne_bytes(length) as usize];
                theirs.read_exact(&mut body).unwrap();
                seen.push(serde_json::from_slice(&body).unwrap());
                theirs.write_all(&framed(answer)).unwrap();
            }
            seen
        });

        let mut greetd = Greetd::from_stream(ours);
        let asked = greetd
            .ask(&Request::CreateSession {
                username: "simon".to_owned(),
            })
            .unwrap();
        assert!(matches!(
            asked,
            Response::AuthMessage {
                auth_message_type: AuthMessageType::Secret,
                ..
            }
        ));
        assert_eq!(
            greetd
                .ask(&Request::PostAuthMessageResponse {
                    response: Some("hunter2".to_owned())
                })
                .unwrap(),
            Response::Success
        );
        assert_eq!(
            greetd
                .ask(&Request::StartSession {
                    cmd: vec!["bitui-compositor".to_owned()],
                    env: Vec::new(),
                })
                .unwrap(),
            Response::Success
        );

        let seen = server.join().unwrap();
        assert_eq!(seen[0]["type"], "create_session");
        assert_eq!(seen[1]["response"], "hunter2");
        assert_eq!(seen[2]["cmd"][0], "bitui-compositor");
    }
}
