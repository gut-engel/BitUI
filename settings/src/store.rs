//! Themes from the internet.
//!
//! gnome-look.org, pling.com and store.kde.org are three faces of
//! one site, and it answers the Open Collaboration Services API.
//! That is what this speaks: a search returns names, authors,
//! download counts and the addresses of the files themselves.
//!
//! **Nothing here runs unless the person turns it on.** Settings
//! asks the network only while the Themes page is open and
//! `browse_online` is set, and the request carries nothing but the
//! search text — no name, no machine, no identifier of any kind.
//! The switch is in the page, one click away, and with it off not
//! a byte leaves.
//!
//! The requests go through `curl`, which every system has, rather
//! than through an HTTP stack linked into Settings. That keeps a
//! TLS implementation and an async runtime out of a program whose
//! job is to edit a config file, and it means the network code is
//! in a separate process that can be killed.

use serde::Deserialize;

/// Where themes can be fetched from.
///
/// One site today, but the shape allows for more, and the category
/// numbers differ per kind so they belong together with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source {
    pub name: &'static str,
    pub api: &'static str,
}

/// The Open Collaboration Services endpoint the three sites share.
pub const OPENDESKTOP: Source = Source {
    name: "gnome-look.org",
    api: "https://api.opendesktop.org/ocs/v1",
};

/// Every source offered.
///
/// One today. The page does not show a chooser for a list of one,
/// so this is read only by the test that checks each has an
/// address — which is what will catch a second one being added
/// without being wired up.
#[allow(dead_code)]
pub const SOURCES: &[Source] = &[OPENDESKTOP];

/// The category numbers, which are the site's own.
///
/// Found by reading its category list; they are stable and have
/// been for years. An unknown kind has none, and is simply not
/// offered online.
pub fn categories(kind: crate::themes::Kind) -> &'static [u32] {
    use crate::themes::Kind;
    match kind {
        // "Full Icon Themes" and the rest of the icon category.
        Kind::Icons => &[132],
        Kind::Cursors => &[107],
        // GTK 3, GTK 2 and GNOME Shell, which is what an
        // application style means on this desktop.
        Kind::Style => &[135, 136, 134],
        Kind::Fonts => &[103],
    }
}

/// One theme as the site describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub id: String,
    pub name: String,
    pub author: String,
    pub downloads: u64,
    pub score: u32,
    /// The files offered, best first.
    pub files: Vec<Download>,
}

/// One downloadable file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub name: String,
    pub url: String,
    /// As the site reports it, in kilobytes.
    pub kilobytes: u64,
    pub md5: Option<String>,
}

impl Listing {
    /// The file to fetch: the first that looks like a theme.
    ///
    /// A listing often offers the theme, a screenshot pack and a
    /// `.deb`, and picking the first of them blindly would get the
    /// wrong one.
    pub fn best_file(&self) -> Option<&Download> {
        self.files
            .iter()
            .find(|file| crate::themes::package_of(&file.name).is_some())
    }
}

/// Build the address of a search.
///
/// Pure, so what is actually asked of the site can be checked —
/// including that the search text is escaped and that nothing about
/// the person is in it.
pub fn search_url(
    source: Source,
    kind: crate::themes::Kind,
    search: &str,
    page: u32,
    per_page: u32,
) -> String {
    let categories: Vec<String> = categories(kind).iter().map(u32::to_string).collect();
    let mut url = format!(
        "{}/content/data?format=json&categories={}&page={}&pagesize={}",
        source.api,
        categories.join("x"),
        page,
        per_page.clamp(1, 100),
    );
    let search = search.trim();
    if search.is_empty() {
        // Nothing typed: the most downloaded, which is a better
        // first page than the most recent.
        url.push_str("&sortmode=down");
    } else {
        url.push_str("&sortmode=down&search=");
        url.push_str(&escape(search));
    }
    url
}

/// Percent-encode a query value.
///
/// Everything but the unreserved characters, so a search for
/// `a&b=c` cannot add parameters of its own to the request.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The reply, as far as this needs to read it.
#[derive(Debug, Deserialize)]
struct Reply {
    status: Option<String>,
    message: Option<String>,
    data: Option<Vec<serde_json::Value>>,
}

/// What went wrong with a search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failed {
    /// `curl` is not installed.
    NoCurl,
    /// The request did not complete.
    Unreachable(String),
    /// The site answered, but not with what was asked for.
    Refused(String),
    /// The answer was not the shape it should be.
    Unreadable,
}

impl Failed {
    pub fn message(&self) -> String {
        match self {
            Failed::NoCurl => "curl is not installed, so themes cannot be fetched.".to_owned(),
            Failed::Unreachable(why) => format!("Could not reach the site: {why}"),
            Failed::Refused(why) => format!("The site said: {why}"),
            Failed::Unreadable => "The site answered with something unexpected.".to_owned(),
        }
    }
}

/// Read a search reply.
pub fn parse(json: &str) -> Result<Vec<Listing>, Failed> {
    let reply: Reply = serde_json::from_str(json).map_err(|_| Failed::Unreadable)?;
    if reply.status.as_deref() != Some("ok") {
        let why = reply
            .message
            .filter(|message| !message.is_empty())
            .unwrap_or_else(|| "the request was refused".to_owned());
        return Err(Failed::Refused(why));
    }
    let Some(data) = reply.data else {
        return Ok(Vec::new());
    };

    let mut listings = Vec::new();
    for item in data {
        let text = |key: &str| {
            item.get(key)
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .to_owned()
        };
        // The site reports numbers as strings about half the time.
        let number = |key: &str| -> u64 {
            item.get(key)
                .and_then(|value| {
                    value
                        .as_u64()
                        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
                })
                .unwrap_or(0)
        };
        let name = text("name");
        if name.is_empty() {
            continue;
        }

        // The files are numbered keys: downloadlink1, downloadname1
        // and so on, up to however many were uploaded.
        let mut files = Vec::new();
        for index in 1..=24 {
            let url = text(&format!("downloadlink{index}"));
            if url.is_empty() {
                continue;
            }
            // Only addresses that are plainly addresses, so a
            // field holding something else cannot be handed to
            // curl.
            if !url.starts_with("https://") {
                continue;
            }
            let file_name = text(&format!("downloadname{index}"));
            let md5 = text(&format!("downloadmd5sum{index}"));
            files.push(Download {
                name: if file_name.is_empty() {
                    format!("download{index}")
                } else {
                    file_name
                },
                url,
                kilobytes: number(&format!("downloadsize{index}")),
                md5: (!md5.is_empty()).then_some(md5),
            });
        }

        listings.push(Listing {
            id: text("id"),
            name,
            author: text("personid"),
            downloads: number("downloads"),
            score: number("score") as u32,
            files,
        });
    }
    Ok(listings)
}

/// How a number of downloads is shown.
pub fn downloads_label(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M downloads", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{}k downloads", count / 1_000)
    } else {
        format!("{count} downloads")
    }
}

/// Fetch a URL into memory with `curl`.
///
/// The arguments are a list, never a shell line. `--proto =https`
/// and `--max-redirs` keep a redirect from sending the request
/// somewhere else entirely, and the limits stop a hostile or broken
/// answer from filling memory or hanging the window.
fn fetch(url: &str, into: Option<&std::path::Path>) -> Result<Vec<u8>, Failed> {
    let mut command = std::process::Command::new("curl");
    command.args([
        "--silent",
        "--show-error",
        "--location",
        "--proto",
        "=https",
        "--max-redirs",
        "5",
        "--max-time",
        "40",
        "--connect-timeout",
        "10",
        // A generic name. Nothing about the person or the machine
        // goes to the site.
        "--user-agent",
        "BitUI-Settings",
    ]);
    if let Some(path) = into {
        command.args(["--output".as_ref(), path.as_os_str()]);
        // A theme is a few megabytes; a gigabyte is not a theme.
        command.args(["--max-filesize", "268435456"]);
    }
    command.arg("--");
    command.arg(url);

    let output = match command.output() {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(Failed::NoCurl),
        Err(error) => return Err(Failed::Unreachable(error.to_string())),
    };
    if !output.status.success() {
        let why = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(Failed::Unreachable(if why.is_empty() {
            "the request failed".to_owned()
        } else {
            why
        }));
    }
    Ok(output.stdout)
}

/// Search a source. Only ever called with the switch turned on.
pub fn search(
    source: Source,
    kind: crate::themes::Kind,
    text: &str,
    page: u32,
) -> Result<Vec<Listing>, Failed> {
    let url = search_url(source, kind, text, page, 24);
    let body = fetch(&url, None)?;
    parse(&String::from_utf8_lossy(&body))
}

/// Download one file to a path.
pub fn download(file: &Download, to: &std::path::Path) -> Result<(), Failed> {
    if !file.url.starts_with("https://") {
        return Err(Failed::Refused("that is not an address".to_owned()));
    }
    fetch(&file.url, Some(to))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::themes::Kind;

    #[test]
    fn a_search_asks_for_the_right_categories() {
        let url = search_url(OPENDESKTOP, Kind::Icons, "", 0, 24);
        assert!(url.starts_with("https://api.opendesktop.org/ocs/v1/content/data?"));
        assert!(url.contains("categories=132"));
        assert!(url.contains("format=json"));
        // Nothing typed: the most downloaded first.
        assert!(url.contains("sortmode=down"));
        assert!(!url.contains("search="));

        // Several categories are joined the way the site wants.
        let style = search_url(OPENDESKTOP, Kind::Style, "", 0, 24);
        assert!(style.contains("categories=135x136x134"), "{style}");
    }

    #[test]
    fn what_is_typed_cannot_add_parameters_of_its_own() {
        let url = search_url(OPENDESKTOP, Kind::Icons, "a&pagesize=9999&b", 0, 24);
        // Exactly one pagesize, and it is ours.
        assert_eq!(url.matches("pagesize=").count(), 1);
        assert!(url.contains("pagesize=24"));
        assert!(!url.contains("pagesize=9999"));
        assert!(url.contains("search=a%26pagesize%3D9999%26b"));
    }

    #[test]
    fn a_search_carries_nothing_about_the_person() {
        let url = search_url(OPENDESKTOP, Kind::Icons, "whitesur", 0, 24);
        for leak in [
            "user",
            "uid",
            "host",
            "machine",
            "@",
            "token",
            "id=",
            "home",
        ] {
            assert!(
                !url.contains(leak),
                "the address should carry nothing identifying: {url}"
            );
        }
    }

    #[test]
    fn a_page_size_is_kept_within_what_the_site_allows() {
        assert!(search_url(OPENDESKTOP, Kind::Icons, "", 0, 0).contains("pagesize=1"));
        assert!(search_url(OPENDESKTOP, Kind::Icons, "", 0, 5000).contains("pagesize=100"));
    }

    #[test]
    fn escaping_leaves_ordinary_text_alone() {
        assert_eq!(escape("WhiteSur"), "WhiteSur");
        assert_eq!(escape("a-b_c.d~e"), "a-b_c.d~e");
        assert_eq!(escape("a b"), "a%20b");
        assert_eq!(escape("a&b"), "a%26b");
        assert_eq!(escape("ü"), "%C3%BC");
    }

    /// A reply shaped the way the site really answers, cut down.
    const REPLY: &str = r#"{
      "status": "ok", "statuscode": 100, "message": "", "totalitems": 2,
      "data": [
        {
          "id": "1405756",
          "name": "WhiteSur icon theme",
          "personid": "vinceliuice",
          "downloads": "1838613",
          "score": "92",
          "downloadlink1": "https://files06.pling.com/api/files/download/j/abc",
          "downloadname1": "01-WhiteSur.tar.xz",
          "downloadsize1": "5429",
          "downloadmd5sum1": "1efbdb15f1a1abdc82d41468249b4b7b",
          "downloadlink2": "https://files06.pling.com/api/files/download/j/def",
          "downloadname2": "WhiteSur-red.tar.xz",
          "downloadsize2": "5424"
        },
        {
          "id": "2299216",
          "name": "MacTahoe-icon-theme",
          "personid": "vinceliuice",
          "downloads": 89013,
          "score": 74
        }
      ]
    }"#;

    #[test]
    fn a_reply_becomes_a_list_of_themes() {
        let listings = parse(REPLY).expect("a list");
        assert_eq!(listings.len(), 2);

        let first = &listings[0];
        assert_eq!(first.name, "WhiteSur icon theme");
        assert_eq!(first.author, "vinceliuice");
        // The site writes numbers as text about half the time.
        assert_eq!(first.downloads, 1_838_613);
        assert_eq!(first.score, 92);
        assert_eq!(first.files.len(), 2);
        assert_eq!(first.files[0].name, "01-WhiteSur.tar.xz");
        assert_eq!(first.files[0].kilobytes, 5429);
        assert_eq!(
            first.files[0].md5.as_deref(),
            Some("1efbdb15f1a1abdc82d41468249b4b7b")
        );
        assert_eq!(first.files[1].md5, None);

        // And a listing with real numbers reads the same.
        assert_eq!(listings[1].downloads, 89_013);
        assert!(listings[1].files.is_empty());
    }

    #[test]
    fn the_file_chosen_is_one_that_is_actually_a_theme() {
        let listing = Listing {
            id: "1".into(),
            name: "Thing".into(),
            author: "someone".into(),
            downloads: 0,
            score: 0,
            files: vec![
                Download {
                    name: "screenshots.7z".into(),
                    url: "https://x/1".into(),
                    kilobytes: 1,
                    md5: None,
                },
                Download {
                    name: "Thing.tar.xz".into(),
                    url: "https://x/2".into(),
                    kilobytes: 2,
                    md5: None,
                },
            ],
        };
        // `.7z` is not something this can unpack, so it is skipped.
        assert_eq!(listing.best_file().unwrap().name, "Thing.tar.xz");

        let nothing = Listing {
            files: vec![Download {
                name: "notes.pdf".into(),
                url: "https://x/1".into(),
                kilobytes: 1,
                md5: None,
            }],
            ..listing.clone()
        };
        assert!(nothing.best_file().is_none());
    }

    #[test]
    fn an_address_that_is_not_https_is_dropped() {
        let reply = r#"{"status":"ok","data":[{"name":"Thing",
          "downloadlink1":"file:///etc/passwd","downloadname1":"a.tar.gz",
          "downloadlink2":"http://insecure/x","downloadname2":"b.tar.gz",
          "downloadlink3":"https://good/x","downloadname3":"c.tar.gz"}]}"#;
        let listings = parse(reply).expect("a list");
        assert_eq!(listings[0].files.len(), 1);
        assert_eq!(listings[0].files[0].url, "https://good/x");
    }

    #[test]
    fn an_error_from_the_site_is_reported_rather_than_shown_as_nothing() {
        let reply = r#"{"status":"error","statuscode":410,
          "message":"This API endpoint is no longer supported."}"#;
        match parse(reply) {
            Err(Failed::Refused(why)) => assert!(why.contains("no longer supported")),
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn nonsense_is_not_a_crash() {
        for text in ["", "not json", "[]", "{}", r#"{"status":"ok"}"#] {
            // Either a refusal or an empty list, never a panic.
            let _ = parse(text);
        }
        assert_eq!(parse(r#"{"status":"ok","data":[]}"#), Ok(Vec::new()));
        assert_eq!(parse("not json"), Err(Failed::Unreadable));
    }

    #[test]
    fn a_listing_with_no_name_is_skipped_rather_than_shown_blank() {
        let reply = r#"{"status":"ok","data":[{"id":"1"},{"id":"2","name":"Real"}]}"#;
        let listings = parse(reply).expect("a list");
        assert_eq!(listings.len(), 1);
        assert_eq!(listings[0].name, "Real");
    }

    #[test]
    fn download_counts_read_the_way_people_say_them() {
        assert_eq!(downloads_label(42), "42 downloads");
        assert_eq!(downloads_label(5_400), "5k downloads");
        assert_eq!(downloads_label(1_838_613), "1.8M downloads");
    }

    #[test]
    fn every_kind_has_somewhere_to_look_and_every_failure_says_something() {
        for kind in crate::themes::Kind::ALL {
            assert!(!categories(kind).is_empty(), "{kind:?} has no category");
        }
        for failed in [
            Failed::NoCurl,
            Failed::Unreachable("x".into()),
            Failed::Refused("x".into()),
            Failed::Unreadable,
        ] {
            assert!(!failed.message().is_empty());
        }
        assert!(!SOURCES.is_empty());
    }

    /// The real site, really asked.
    ///
    /// Ignored by default: it needs the network, and a test suite
    /// that fails because a website is down is a test suite people
    /// stop trusting. Run it with
    /// `cargo test -p bitui-settings -- --ignored live_site`.
    #[test]
    #[ignore]
    fn the_live_site_answers_in_the_shape_this_expects() {
        for kind in crate::themes::Kind::ALL {
            let listings = match search(OPENDESKTOP, kind, "", 0) {
                Ok(listings) => listings,
                Err(Failed::Unreachable(why)) => {
                    println!("{kind:?}: offline, skipping ({why})");
                    continue;
                }
                Err(other) => panic!("{kind:?}: {}", other.message()),
            };
            assert!(!listings.is_empty(), "{kind:?} returned nothing");
            let with_files = listings.iter().filter(|l| l.best_file().is_some()).count();
            println!(
                "{kind:?}: {} listings, {with_files} with a file this can unpack; first is {:?} by {:?}",
                listings.len(),
                listings[0].name,
                listings[0].author,
            );
            assert!(
                with_files > 0,
                "{kind:?}: not one listing offered a file this could install"
            );
            for listing in &listings {
                assert!(!listing.name.is_empty());
                for file in &listing.files {
                    assert!(file.url.starts_with("https://"), "{:?}", file.url);
                }
            }
        }
    }

    #[test]
    fn downloading_refuses_an_address_that_is_not_one() {
        let bad = Download {
            name: "a.tar.gz".into(),
            url: "file:///etc/passwd".into(),
            kilobytes: 1,
            md5: None,
        };
        assert!(matches!(
            download(&bad, std::path::Path::new("/tmp/nope")),
            Err(Failed::Refused(_))
        ));
        assert!(!std::path::Path::new("/tmp/nope").exists());
    }
}
