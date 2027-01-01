//! The sandbox around the copy on macOS: what it takes to keep the client away from a regular Discord, and nothing else.
//! This is a product and no cage, so whatever is not named here stays open.
//!
//! The guard sets it up before the client's code runs, and every program that the client starts itself is in it too.
//! Two kinds are not:
//!
//! - What the user opens: links, a browser, a regular Discord. macOS starts those, not the client.
//! - The helpers of the web framework that set up a sandbox of their own. macOS refuses a second one inside another. So
//!   the copy's own program may leave ours, and only the guard is then in charge: it sets ours up again, or, asked with
//!   [`WEB`], turns into such a helper and into nothing else.
//!
//! The rules are in the language of Apple's sandbox, which Apple does not document for others. Chromium relies on it too.

/// In [`TASK`](crate::TASK): turn into the web helper that [`HELPER`] names.
pub const WEB: &str = "web";
pub const HELPER: &str = "LYRACORD_HELPER";
/// Chromium gives this argument to a helper that gets a sandbox of its own, and to no other.
pub const SWITCH: &str = "--seatbelt-client=";

/// The real names of this user's places.
#[derive(Clone, Copy, Debug)]
pub struct Places<'a> {
    pub home: &'a str,
    /// The copy's program.
    pub program: &'a str,
    /// The user's folder for caches of the system.
    pub caches: &'a str,
    /// The user's folder for temporary files.
    pub temporary: &'a str,
}

/// Names of a regular client. Each also stands for everything that begins with it, such as its other channels. They come
/// from the files of the official build; `docs/macos-copy.md` says which from where.
#[derive(Clone, Copy, Debug)]
pub struct Regular {
    /// As macOS knows its programs, the groups that they share, its sign-in store and its updater.
    pub identifiers: &'static [&'static str],
    /// Its other folders and files.
    pub names: &'static [&'static str],
}

pub const DISCORD: Regular = Regular {
    identifiers: &[
        "com.hnc.Discord",
        "group.com.hnc.Discord",
        // Its vendor at Apple: each group of it, whatever its name.
        "53Q6R32WPB.",
        // The store is `com.discord.libdiscord.storage.*`, the login item `com.discord.launcher.*` and the updater
        // `com.discord.discord.ShipIt`.
        "com.discord.",
    ],
    names: &["discord", "Discord", "libdiscord"],
};

/// For a guard with the feature `qa`: no test on a Mac may use the real names.
pub const STAND_IN: Regular = Regular {
    identifiers: &[
        "dev.lyracord.test.regular",
        "group.dev.lyracord.test.regular",
        "TESTTEAM.",
        "dev.lyracord.teststore.",
    ],
    names: &["standin-regular", "Standin-regular", "libstandin"],
};

/// Where programs, and macOS for them, keep something under their name in the user's library.
const AREAS: [&str; 17] = [
    "Application Scripts",
    "Application Support",
    "Application Support/CrashReporter",
    // With that very name, from an older client.
    "Application%20Support",
    "Caches",
    "Containers",
    "Cookies",
    "Group Containers",
    "HTTPStorages",
    "LaunchAgents",
    "Logs",
    "Logs/DiagnosticReports",
    "Preferences",
    "Preferences/ByHost",
    "Saved Application State",
    "Sounds",
    "WebKit",
];

/// A text in the language of the rules. `None` when it has a sign that does not belong into a path.
fn quoted(text: &str) -> Option<String> {
    let is_plain = !text.is_empty() && !text.chars().any(char::is_control);
    is_plain.then(|| format!("\"{}\"", text.replace('\\', r"\\").replace('"', "\\\"")))
}

/// The rules. The last one that fits counts. `None` when a place cannot be named in them.
pub fn profile(regular: &Regular, places: &Places<'_>) -> Option<String> {
    let Regular { identifiers, names } = regular;
    let all = || identifiers.iter().chain(*names);
    // Only in the user's own library: the copy has folders of the same names, in the library of its own `HOME`.
    let library = AREAS
        .iter()
        .flat_map(|area| all().map(move |name| (area, name)));
    let library = library
        .map(|(area, name)| format!("(prefix (string-append home \"/Library/{area}/{name}\"))"));
    // The system names folders there after the program, and those of Apple's web view after both.
    let passing = ["caches", "temporary"].into_iter().flat_map(|folder| {
        identifiers.iter().map(move |name| {
            format!("(regex (string-append \"^\" (regex-quote {folder}) \"/[^/]*\" (regex-quote \"{name}\")))")
        })
    });
    let files: Vec<_> = library.chain(passing).collect();
    let files = files.join("\n  ");
    let settings = identifiers.iter();
    let settings = settings.map(|name| format!("(preference-domain-prefix \"{name}\")"));
    let settings = settings.collect::<Vec<_>>().join(" ");
    let own = crate::IDENTIFIER;
    let [home, program] = [quoted(places.home)?, quoted(places.program)?];
    let [caches, temporary] = [quoted(places.caches)?, quoted(places.temporary)?];
    Some(format!(
        r#"(version 1)
(define home {home})
(define program {program})
(define caches {caches})
(define temporary {temporary})
(allow default)
; The regular client's files, and its settings wherever they are asked for.
(deny file-read* file-write* file-issue-extension
  {files})
(deny user-preference-read {settings})
; Settings of any other program. The service that keeps them asks these rules too.
(deny user-preference-write)
(allow user-preference-write (preference-domain-prefix "{own}"))
(deny file-write* (subpath (string-append home "/Library/Preferences")))
(allow file-write* (prefix (string-append home "/Library/Preferences/{own}")))
(deny file-write* (subpath "/Applications"))
(deny signal)
(allow signal (target self) (target children) (target same-sandbox))
; The client needs the keychain for its own record, and its guard answers for every request. Nobody else of the copy has
; a guard, and macOS lets any program write over a record without a question.
(with-filter (require-not (process-path program))
  (deny mach-lookup
    (global-name "com.apple.SecurityServer")
    (global-name-prefix "com.apple.securityd"))
  (deny file-read* file-write* (subpath (string-append home "/Library/Keychains"))))
; The guard is the first to run in this program.
(allow process-exec* (literal program) (with no-sandbox))
"#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name with a sign of the language in it would change the rules instead of filling them in.
    #[test]
    fn names_are_plain_and_rules_complete() {
        for regular in [DISCORD, STAND_IN] {
            let names = regular.identifiers.iter().chain(regular.names);
            for name in names.chain(&[crate::IDENTIFIER]) {
                let is_plain =
                    |letter: char| letter.is_ascii_alphanumeric() || ".-".contains(letter);
                assert!(!name.is_empty() && name.chars().all(is_plain), "{name}");
            }
            let places = Places {
                home: "/Users/a",
                program: "/p",
                caches: "/c",
                temporary: "/t",
            };
            let rules = profile(&regular, &places).unwrap();
            let count = |sign| rules.matches(sign).count();
            assert_eq!(count('('), count(')'));
            assert_eq!(count('"') % 2, 0);
        }
    }

    #[test]
    fn a_place_cannot_end_its_own_text() {
        assert_eq!(quoted(r#"/a "b" \c"#).unwrap(), r#""/a \"b\" \\c""#);
        for wrong in ["", "/a\nb", "/a\0"] {
            assert_eq!(quoted(wrong), None);
        }
    }

    /// On the Mac of somebody with a regular Discord, after every new build of it. Looks at names of folders and files and
    /// opens none.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "needs a regular Discord on this Mac"]
    fn every_name_of_a_regular_client_on_this_mac_is_in_the_rules() {
        // macOS asks the user before it shows these. Others it refuses without a question.
        const ASKING: [&str; 6] = [
            "AddressBook",
            "Calendars",
            "CloudStorage",
            "Contacts",
            "Mobile Documents",
            "Reminders",
        ];
        let library = std::env::home_dir().unwrap().join("Library");
        // Also folders that the rules do not know, and the library itself. A link could lead to a place that asks.
        let (folders, mut closed): (Vec<_>, Vec<_>) = std::fs::read_dir(&library)
            .unwrap()
            .map(|entry| entry.unwrap())
            .filter(|entry| !entry.file_type().unwrap().is_file())
            .map(|entry| {
                let is_folder = entry.file_type().unwrap().is_dir();
                (entry.file_name().into_string().unwrap(), is_folder)
            })
            .partition(|(name, is_folder)| *is_folder && !ASKING.contains(&name.as_str()));
        let folders = folders.into_iter().map(|(name, _)| name);
        let deeper = AREAS.iter().filter(|area| area.contains('/'));
        let deeper = deeper.map(|area| (*area).to_owned());
        let (mut known, mut missing) = (0, vec![]);
        for area in folders.chain(deeper).chain([String::new()]) {
            let Ok(entries) = std::fs::read_dir(library.join(&area)) else {
                closed.push((area, true));
                continue;
            };
            for entry in entries {
                let name = entry.unwrap().file_name().into_string().unwrap();
                let small = name.to_lowercase();
                if !["discord", "hnc.", "53q6r32wpb"]
                    .iter()
                    .any(|sign| small.contains(sign))
                {
                    continue;
                }
                let mut rules = DISCORD.identifiers.iter().chain(DISCORD.names);
                if AREAS.contains(&area.as_str()) && rules.any(|rule| name.starts_with(rule)) {
                    known += 1;
                } else {
                    missing.push(format!("{area}/{name}"));
                }
            }
        }
        let closed: Vec<_> = closed.into_iter().map(|(name, _)| name).collect();
        eprintln!("{known} names are in the rules; not looked at: {closed:?}");
        assert!(known > 0, "there is no regular Discord");
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
