//! Where the login screen gets its desktop picture.
//!
//! The greeter does not run as the person logging in — it runs as the
//! `greeter` user, before anyone has authenticated, which is the whole
//! point of greetd's design. So it cannot read a wallpaper out of a home
//! directory: that directory may be encrypted, may be on a disk not yet
//! unlocked, and is in any case none of this process's business.
//!
//! It reads a system-wide file instead, and falls back to BitUI's own
//! gradient when there is not one. `BITUI_CONFIG` overrides everything,
//! which is what the tests use.

use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Default, Deserialize)]
struct Config {
    #[serde(default)]
    appearance: Appearance,
}

// Deliberately *not* `deny_unknown_fields`: this reads the same file the
// compositor does, and that file is full of keys the login screen has no
// opinion about. Refusing to parse because of a key meant for someone
// else would lose the one key it does care about.
#[derive(Debug, Default, Deserialize)]
struct Appearance {
    #[serde(default)]
    wallpaper: Option<PathBuf>,
}

/// The files to look in, best first.
fn candidates() -> Vec<PathBuf> {
    if let Some(explicit) = std::env::var_os("BITUI_CONFIG") {
        return vec![PathBuf::from(explicit)];
    }

    let mut paths = Vec::new();
    // A system-wide picture for the login screen: the one place a
    // greeter can read from on every machine.
    paths.push(PathBuf::from("/etc/bitui/config.toml"));
    // And, for a greeter running as a real user — which is how it is
    // tested, and how someone might run it to look at it — their own.
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME") {
        paths.push(PathBuf::from(dir).join("bitui/config.toml"));
    } else if let Some(home) = std::env::var_os("HOME") {
        paths.push(PathBuf::from(home).join(".config/bitui/config.toml"));
    }
    paths
}

/// The configured desktop picture, if there is one and it is readable.
pub fn wallpaper_path() -> Option<PathBuf> {
    wallpaper_from(&candidates())
}

/// The same, over a given list of files: the part worth testing,
/// separated from the part that reads the environment.
///
/// Taking the list as an argument rather than reading `BITUI_CONFIG`
/// inside the loop is not a style preference. Environment variables are
/// process-global, `cargo test` runs tests in threads, and two tests
/// each setting and clearing the same variable race — which is exactly
/// what the first version of these tests did.
fn wallpaper_from(paths: &[PathBuf]) -> Option<PathBuf> {
    for path in paths {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        match toml::from_str::<Config>(&text) {
            Ok(config) => {
                if let Some(wallpaper) = config.appearance.wallpaper {
                    tracing::info!("wallpaper from {}", path.display());
                    return Some(wallpaper);
                }
            }
            Err(why) => {
                // Not fatal. A login screen that refuses to come up
                // because of a syntax error in a picture setting is a
                // machine nobody can log into.
                tracing::warn!("{} is not valid TOML: {why}", path.display());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A config file of its own for each test, named after the test, so
    /// nothing is shared between threads.
    fn config_file(name: &str, contents: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bitui-greeter-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch directory");
        let path = dir.join(format!("{name}.toml"));
        std::fs::write(&path, contents).expect("writing the config");
        path
    }

    #[test]
    fn the_wallpaper_is_read_from_the_config() {
        let path = config_file(
            "plain",
            "[appearance]\nwallpaper = \"/usr/share/backgrounds/x.png\"\n",
        );
        assert_eq!(
            wallpaper_from(&[path]),
            Some(PathBuf::from("/usr/share/backgrounds/x.png"))
        );
    }

    #[test]
    fn keys_meant_for_the_compositor_do_not_stop_it_reading_the_one_it_wants() {
        // The real file is full of these. Refusing to parse would lose
        // the wallpaper over a key this process has no opinion about.
        let path = config_file(
            "full",
            "[appearance]\ntheme = \"dark\"\nbar_height = 28\n\
             wallpaper = \"/p.jpg\"\npanels = true\n\n\
             [network]\nfoo = 1\n\n[[outputs]]\nname = \"DP-1\"\n",
        );
        assert_eq!(wallpaper_from(&[path]), Some(PathBuf::from("/p.jpg")));
    }

    #[test]
    fn no_wallpaper_configured_is_not_an_error() {
        let path = config_file("none", "[appearance]\ntheme = \"dark\"\n");
        assert_eq!(wallpaper_from(&[path]), None);
    }

    #[test]
    fn a_broken_config_leaves_the_login_screen_usable() {
        // A login screen that refuses to come up because of a syntax
        // error in a picture setting is a machine nobody can log into.
        let path = config_file("broken", "[appearance\nthis is not toml at all");
        assert_eq!(wallpaper_from(&[path]), None);
    }

    #[test]
    fn a_file_that_is_not_there_is_skipped_for_the_next_one() {
        let good = config_file("fallback", "[appearance]\nwallpaper = \"/b.png\"\n");
        let missing = PathBuf::from("/nonexistent/bitui/config.toml");
        assert_eq!(
            wallpaper_from(&[missing, good]),
            Some(PathBuf::from("/b.png"))
        );
    }

    #[test]
    fn the_system_file_is_consulted_before_a_users_own() {
        // The greeter runs as the `greeter` user, so /etc is the one
        // place it can rely on. Order matters, and this pins it.
        let paths = candidates();
        if std::env::var_os("BITUI_CONFIG").is_none() {
            assert_eq!(paths.first(), Some(&PathBuf::from("/etc/bitui/config.toml")));
        }
    }
}
