//! The objects of the secret service, as its specification names them.

pub(super) const SERVICE: &str = "/org/freedesktop/secrets";
/// The collection for new records.
pub(super) const DEFAULT: &str = "/org/freedesktop/secrets/aliases/default";

/// What a path names by its form. That says nothing about which object it is, or whether it exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    Service,
    Collection,
    Item,
    Session,
    Prompt,
    Elsewhere,
}

pub(super) fn is_secret(path: &str) -> bool {
    path.strip_prefix(SERVICE)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

pub(super) fn place(path: &str) -> Place {
    let Some(rest) = path.strip_prefix(SERVICE) else {
        return Place::Elsewhere;
    };
    match rest.split('/').collect::<Vec<_>>()[..] {
        [""] => Place::Service,
        ["", "collection" | "aliases", _] => Place::Collection,
        ["", "collection" | "aliases", _, _] => Place::Item,
        ["", "session", _] => Place::Session,
        ["", "prompt", _] => Place::Prompt,
        _ => Place::Elsewhere,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_of_a_path_tells_its_place() {
        for (path, expected) in [
            ("", Place::Service),
            ("/aliases/default", Place::Collection),
            ("/collection/login", Place::Collection),
            ("/collection/login/1", Place::Item),
            ("/aliases/default/1", Place::Item),
            ("/session/s1", Place::Session),
            ("/prompt/p1", Place::Prompt),
            ("/collection", Place::Elsewhere),
            ("/collection/a/b/c", Place::Elsewhere),
            ("/other/a", Place::Elsewhere),
            ("andmore", Place::Elsewhere),
        ] {
            assert_eq!(place(&format!("{SERVICE}{path}")), expected, "{path}");
        }
        assert!(!is_secret("/org/freedesktop/secretsandmore"));
        assert!(is_secret(SERVICE) && is_secret("/org/freedesktop/secrets/prompt/p1"));
    }
}
