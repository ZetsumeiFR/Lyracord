//! Gives the copy an identity of its own in the eyes of macOS.

use std::ffi::OsStr;
use std::path::Path;

use lyracord_core::copy::PROGRAM;
use lyracord_guard::settings;
use plist::{Dictionary, Value};

/// The client that a copy is made of, in the eyes of macOS.
#[derive(Clone, Copy, Debug)]
pub struct Original<'a> {
    /// What its identifiers begin with.
    pub identifier: &'a str,
    /// How it is called in the names that the user sees.
    pub name: &'a str,
    /// Who must have signed it, as a rule of macOS. `None` in tests.
    pub signer: Option<&'a str>,
}

/// The official client of Discord.
pub const DISCORD: Original<'static> = Original {
    identifier: "com.hnc.Discord",
    name: "Discord",
    signer: Some("anchor apple generic and certificate leaf[subject.OU] = \"53Q6R32WPB\""),
};

pub const OWN: &str = "dev.lyracord.phoenix";
const OWN_NAME: &str = "Lyracord Phoenix";

/// What would make macOS give the copy the links, services and activities that belong to the regular client.
const SHARED: [&str; 5] = [
    "CFBundleURLTypes",
    "CFBundleDocumentTypes",
    "NSServices",
    "NSUserActivityTypes",
    "CoreSpotlightContinuation",
];

/// Only Apple can grant any other. Without a certificate, macOS ends a program that claims one.
const FREE: [&str; 3] = [
    "com.apple.security.device.",
    "com.apple.security.cs.",
    "com.apple.security.network.",
];

/// What the guard needs to know.
#[derive(Clone, Debug)]
pub struct Guard {
    pub variables: Vec<(&'static str, String)>,
    pub hidden: &'static [&'static str],
    pub library: String,
}

/// Changes an `Info.plist` of the client's. One of anybody else, such as that of the web framework, stays as it
/// is. The one of the client itself gets what the guard needs.
pub fn rename(info: &mut Dictionary, original: Original<'_>, guard: &Guard) {
    let text = |info: &Dictionary, key| info.get(key)?.as_string().map(str::to_owned);
    let Some(rest) = text(info, "CFBundleIdentifier")
        .and_then(|id| id.strip_prefix(original.identifier).map(str::to_owned))
        .filter(|rest| rest.is_empty() || rest.starts_with('.'))
    else {
        return;
    };
    for key in SHARED {
        info.remove(key);
    }
    info.insert("CFBundleIdentifier".into(), format!("{OWN}{rest}").into());
    for key in ["CFBundleName", "CFBundleDisplayName"] {
        if let Some(name) = text(info, key) {
            info.insert(key.into(), name.replace(original.name, OWN_NAME).into());
        }
    }
    if rest.is_empty() {
        let program = Path::new(PROGRAM).file_name().and_then(OsStr::to_str);
        info.insert(
            "CFBundleExecutable".into(),
            program.unwrap_or_default().into(),
        );
        info.insert(settings::ENTRY.into(), guard.to_plist());
    }
}

/// The identifier, if it still is one of the original's vendor. Nothing is ever signed or started under such a one.
pub fn leftover<'a>(info: &'a Dictionary, original: Original<'_>) -> Option<&'a str> {
    let vendor = original.identifier.rsplit_once('.')?.0;
    let id = info.get("CFBundleIdentifier")?.as_string()?;
    let rest = id.strip_prefix(vendor)?;
    rest.starts_with('.').then_some(id)
}

impl Guard {
    fn to_plist(&self) -> Value {
        let variables = self.variables.iter();
        let variables: Dictionary = variables
            .map(|(name, value)| ((*name).to_owned(), Value::from(value.clone())))
            .collect();
        let hidden = self.hidden.iter().map(|name| Value::from(*name)).collect();
        let mut entry = Dictionary::new();
        entry.insert(settings::VARIABLES.into(), variables.into());
        entry.insert(settings::HIDDEN.into(), Value::Array(hidden));
        entry.insert(settings::LIBRARY.into(), self.library.clone().into());
        entry.into()
    }
}

/// The entitlements for a program of the copy, from those of the original. The libraries of the copy have no common
/// certificate, so macOS must not ask for one. `is_client` is for the program that Lyracord changes in memory: of
/// all entitlements that allow it, this one takes the least away.
pub fn entitlements(original: &Dictionary, is_client: bool) -> Dictionary {
    let mut own: Dictionary = original
        .iter()
        .filter(|(key, _)| FREE.iter().any(|free| key.starts_with(free)))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let allow = |own: &mut Dictionary, what: &str| {
        own.insert(format!("com.apple.security.cs.{what}"), true.into());
    };
    allow(&mut own, "disable-library-validation");
    if is_client {
        allow(&mut own, "allow-unsigned-executable-memory");
    }
    own
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard() -> Guard {
        Guard {
            variables: vec![("HOME", "/data/home".to_owned())],
            hidden: &["DISCORD_LAUNCHER_PATH"],
            library: "/data/client/library".to_owned(),
        }
    }

    fn dictionary(entries: &[(&str, Value)]) -> Dictionary {
        let entries = entries.iter();
        entries
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect()
    }

    #[test]
    fn nothing_of_the_regular_client_is_left() {
        let mut info = dictionary(&[
            ("CFBundleIdentifier", "com.hnc.Discord".into()),
            ("CFBundleName", "Discord".into()),
            ("CFBundleDisplayName", "Discord".into()),
            ("CFBundleExecutable", "Discord".into()),
            ("NSMicrophoneUsageDescription", "Discord needs".into()),
        ]);
        for key in SHARED {
            info.insert(key.into(), Value::Array(vec!["discord".into()]));
        }
        rename(&mut info, DISCORD, &guard());
        let text = |key| info.get(key).and_then(Value::as_string);
        assert_eq!(text("CFBundleIdentifier"), Some("dev.lyracord.phoenix"));
        assert_eq!(text("CFBundleName"), Some("Lyracord Phoenix"));
        assert_eq!(text("CFBundleDisplayName"), Some("Lyracord Phoenix"));
        assert_eq!(text("CFBundleExecutable"), Some("Lyracord Phoenix"));
        assert_eq!(text("NSMicrophoneUsageDescription"), Some("Discord needs"));
        assert_eq!(info.len(), 6, "{info:?}");
        let entry = info.get("Lyracord").and_then(Value::as_dictionary).unwrap();
        let variables = entry.get("Variables").and_then(Value::as_dictionary);
        let home = variables.and_then(|all| all.get("HOME")?.as_string());
        assert_eq!(home, Some("/data/home"));
    }

    #[test]
    fn helpers_get_a_name_below_it_and_others_stay() {
        let mut helper = dictionary(&[
            ("CFBundleIdentifier", "com.hnc.Discord.helper.GPU".into()),
            ("CFBundleName", "Discord Helper (GPU)".into()),
        ]);
        rename(&mut helper, DISCORD, &guard());
        let expected = dictionary(&[
            (
                "CFBundleIdentifier",
                "dev.lyracord.phoenix.helper.GPU".into(),
            ),
            ("CFBundleName", "Lyracord Phoenix Helper (GPU)".into()),
        ]);
        assert_eq!(helper, expected);
        for id in ["org.cef.framework", "com.hnc.DiscordOther"] {
            let mut other = dictionary(&[("CFBundleIdentifier", id.into())]);
            let before = other.clone();
            rename(&mut other, DISCORD, &guard());
            assert_eq!(other, before);
        }
    }

    #[test]
    fn no_entitlement_of_discord_is_left() {
        let original = dictionary(&[
            ("com.apple.application-identifier", "x".into()),
            ("com.apple.developer.team-identifier", "x".into()),
            ("keychain-access-groups", Value::Array(vec!["x".into()])),
            ("com.apple.security.application-groups", "x".into()),
            ("com.apple.security.device.camera", true.into()),
            ("com.apple.security.network.client", true.into()),
            ("com.apple.security.cs.allow-jit", true.into()),
        ]);
        let helper = entitlements(&original, false);
        let mut names: Vec<_> = helper.keys().map(String::as_str).collect();
        names.sort_unstable();
        let expected = [
            "com.apple.security.cs.allow-jit",
            "com.apple.security.cs.disable-library-validation",
            "com.apple.security.device.camera",
            "com.apple.security.network.client",
        ];
        assert_eq!(names, expected);
        let client = entitlements(&original, true);
        assert!(client.contains_key("com.apple.security.cs.allow-unsigned-executable-memory"));
        assert_eq!(client.len(), helper.len() + 1);
    }
}
