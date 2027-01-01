//! The session bus of the client, and the way back to the user's for programs that it starts.
//!
//! On Linux `lyracord launch` gives the client a bus address of Lyracord's own, which ends with the client.
//! A program that the client starts can live longer, such as a browser, and has nothing to do with the
//! client's sign-in. So it gets the environment of the user back: from the library, and from stand-ins for
//! the programs that open links, which also work without the library.

use std::env;
use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

/// Where every program finds the session bus.
pub const BUS: &str = "DBUS_SESSION_BUS_ADDRESS";
/// The user's own value of [`BUS`], and empty when there is none. Only set for the client.
pub const USERS_BUS: &str = "LYRACORD_BUS";
/// The name of the folder with the stand-ins, which comes first in the client's `PATH`.
pub const OPENERS: &str = "lyracord-openers";

const PATH: &str = "PATH";

/// The variables that differ from the user's own environment, with the user's values. `None` is for a
/// variable that the user does not have. Empty outside the client.
pub fn users_own(
    variable: impl Fn(&str) -> Option<OsString>,
) -> Vec<(&'static str, Option<OsString>)> {
    let Some(bus) = variable(USERS_BUS) else {
        return Vec::new();
    };
    let mut own = vec![
        (USERS_BUS, None),
        (BUS, Some(bus).filter(|bus| !bus.is_empty())),
    ];
    if let Some(path) = variable(PATH) {
        let others = env::split_paths(&path).filter(|folder| !is_openers(folder));
        // They come from such a list, so they fit into one.
        if let Ok(others) = env::join_paths(others)
            && others != path
        {
            own.push((PATH, Some(others)));
        }
    }
    own
}

/// Lets a program start in the user's own environment.
pub fn give_back(command: &mut Command) {
    for (name, value) in users_own(|name| env::var_os(name)) {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
}

fn is_openers(folder: &Path) -> bool {
    folder.file_name().is_some_and(|name| name == OPENERS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(variables: &[(&str, &str)]) -> Vec<(&'static str, Option<OsString>)> {
        users_own(|name| {
            let found = variables.iter().find(|(known, _)| *known == name);
            found.map(|(_, value)| value.into())
        })
    }

    #[test]
    fn the_users_values_come_back() {
        let found = own(&[
            (USERS_BUS, "unix:path=/run/bus"),
            (BUS, "unix:path=/run/lyracord/bus-1-0"),
            (PATH, "/run/lyracord/lyracord-openers:/bin::/a b"),
        ]);
        let expected = [
            (USERS_BUS, None),
            (BUS, Some("unix:path=/run/bus".into())),
            (PATH, Some("/bin::/a b".into())),
        ];
        assert_eq!(found, expected);
    }

    #[test]
    fn what_the_user_did_not_have_is_gone_and_what_is_the_same_stays() {
        let found = own(&[(USERS_BUS, ""), (BUS, "x"), (PATH, "/bin")]);
        assert_eq!(found, [(USERS_BUS, None), (BUS, None)]);
        assert_eq!(own(&[(BUS, "x"), (PATH, "/lyracord-openers:/bin")]), []);
    }
}
