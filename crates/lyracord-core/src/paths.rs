//! Where Lyracord keeps its files.

use std::ffi::OsString;
use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// Holds the settings.
    pub config: PathBuf,
    /// Holds everything else.
    pub data: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PathsError {
    #[error("LYRACORD_HOME must be an absolute path, not {}", .0.display())]
    RelativeOverride(PathBuf),
    #[error("HOME is not set to an absolute path")]
    NoHome,
}

#[derive(Clone, Copy)]
enum Platform {
    Linux,
    MacOs,
}

const PLATFORM: Platform = if cfg!(target_os = "macos") {
    Platform::MacOs
} else {
    Platform::Linux
};

/// What is where below [`Paths::data`].
impl Paths {
    /// The store of official builds.
    pub fn phoenix(&self) -> PathBuf {
        self.data.join("phoenix")
    }

    /// The client's own data, with the sign-in. Apart from that of a regular Discord.
    pub fn client_data(&self) -> PathBuf {
        self.data.join("discord")
    }

    /// On macOS, the folder with the copy of the client that is started.
    pub fn copy(&self) -> PathBuf {
        self.data.join("client")
    }

    /// The copy's own `HOME`.
    pub fn copy_home(&self) -> PathBuf {
        self.data.join("home")
    }

    /// A link to Lyracord's library, for as long as the copy is to load it.
    pub fn copy_library(&self) -> PathBuf {
        self.copy().join("library")
    }

    /// Exists when the client has had a sign-in of its own, and the user knows.
    pub fn own_sign_in(&self) -> PathBuf {
        self.data.join("own-sign-in")
    }

    /// The answers of earlier searches for sites.
    pub fn site_cache(&self) -> PathBuf {
        self.data.join("cache/sites")
    }

    /// What the plugins store, one file each.
    pub fn plugin_storage(&self) -> PathBuf {
        self.data.join("storage")
    }

    /// Third-party plugins, a folder each.
    pub fn plugins(&self) -> PathBuf {
        self.data.join("plugins")
    }

    /// Which plugin files could not be prepared.
    pub fn plugin_failures(&self) -> PathBuf {
        self.data.join("cache/plugin-failures")
    }

    /// What the running client says about Lyracord.
    pub fn status(&self) -> PathBuf {
        self.data.join("status.json")
    }

    pub fn log(&self) -> PathBuf {
        self.data.join("logs/lyracord.log")
    }
}

impl Paths {
    /// # Errors
    /// When the environment names no usable folder.
    pub fn from_env() -> Result<Self, PathsError> {
        Self::resolve(PLATFORM, |name| std::env::var_os(name))
    }

    fn resolve(
        platform: Platform,
        variable: impl Fn(&str) -> Option<OsString>,
    ) -> Result<Self, PathsError> {
        let folder = |name| {
            variable(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        if let Some(all) = folder("LYRACORD_HOME") {
            // The loader does not run in the folder the command line was called from.
            return if all.is_absolute() {
                Ok(Self {
                    config: all.clone(),
                    data: all,
                })
            } else {
                Err(PathsError::RelativeOverride(all))
            };
        }
        let absolute = |name| folder(name).filter(|path| path.is_absolute());
        let home = |inside: &str| {
            absolute("HOME")
                .map(|home| home.join(inside))
                .ok_or(PathsError::NoHome)
        };
        match platform {
            Platform::Linux => {
                // The XDG specification says to ignore relative paths.
                let base = |name, fallback| absolute(name).map_or_else(|| home(fallback), Ok);
                Ok(Self {
                    config: base("XDG_CONFIG_HOME", ".config")?.join("lyracord"),
                    data: base("XDG_DATA_HOME", ".local/share")?.join("lyracord"),
                })
            }
            Platform::MacOs => {
                let both = home("Library/Application Support/Lyracord")?;
                Ok(Self {
                    config: both.clone(),
                    data: both,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(
        platform: Platform,
        variables: &[(&str, &str)],
    ) -> Result<(String, String), PathsError> {
        let text = |path: PathBuf| path.to_str().expect("UTF-8").to_owned();
        Paths::resolve(platform, |name| {
            variables
                .iter()
                .find(|(known, _)| *known == name)
                .map(|(_, value)| OsString::from(value))
        })
        .map(|paths| (text(paths.config), text(paths.data)))
    }

    #[test]
    fn settings_paths_follow_the_platform_and_the_override() {
        let mac = "/h/Library/Application Support/Lyracord";
        let xdg = [
            ("HOME", "/h"),
            ("XDG_CONFIG_HOME", "/c"),
            ("XDG_DATA_HOME", "/d"),
        ];
        let relative = [
            ("HOME", "/h"),
            ("XDG_CONFIG_HOME", "c"),
            ("XDG_DATA_HOME", ""),
        ];
        let all = [
            ("HOME", "/h"),
            ("XDG_CONFIG_HOME", "/c"),
            ("LYRACORD_HOME", "/l"),
        ];
        for (platform, variables, config, data) in [
            (
                Platform::Linux,
                &xdg[..1],
                "/h/.config/lyracord",
                "/h/.local/share/lyracord",
            ),
            (Platform::Linux, &xdg[..], "/c/lyracord", "/d/lyracord"),
            (
                Platform::Linux,
                &relative[..],
                "/h/.config/lyracord",
                "/h/.local/share/lyracord",
            ),
            (Platform::Linux, &all[..], "/l", "/l"),
            (Platform::MacOs, &xdg[..], mac, mac),
            (Platform::MacOs, &all[..], "/l", "/l"),
        ] {
            let found = resolve(platform, variables);
            assert_eq!(
                found,
                Ok((config.to_owned(), data.to_owned())),
                "{variables:?}"
            );
        }
    }

    #[test]
    fn settings_paths_are_never_relative_to_the_current_folder() {
        for platform in [Platform::Linux, Platform::MacOs] {
            let relative = resolve(platform, &[("HOME", "/h"), ("LYRACORD_HOME", "l")]);
            assert_eq!(relative, Err(PathsError::RelativeOverride("l".into())));
            assert_eq!(resolve(platform, &[("HOME", "h")]), Err(PathsError::NoHome));
            assert_eq!(resolve(platform, &[]), Err(PathsError::NoHome));
        }
    }
}
