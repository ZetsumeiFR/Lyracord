//! The name of the client's records, which its `service` attribute holds.

use std::collections::HashMap;

use crate::refusal::Refusal;

/// Of a regular client, and of the copy as far as it knows.
pub(super) const REGULAR: &str = "com.discord.libdiscord.storage.integrated";
/// Of the copy in the keyring.
pub(super) const OWN: &str = "lyracord.libdiscord.storage.integrated";

pub(super) const SERVICE: &str = "service";

pub(super) type Attributes = HashMap<String, String>;

/// Gives the attributes that the client looks for the name of the copy.
pub(super) fn to_search(attributes: &mut Attributes) {
    if let Some(name) = attributes.get_mut(SERVICE)
        && name == REGULAR
    {
        OWN.clone_into(name);
    }
}

/// Gives the attributes that the client writes the name of the copy. With another name, or none,
/// the record would not be one of its own.
pub(super) fn to_write(attributes: &mut Attributes) -> Result<(), Refusal> {
    rename(attributes, REGULAR, OWN).ok_or(Refusal::denied())
}

/// Gives the attributes of an own record the name that the client knows. Another program may have
/// given it a different one a moment ago.
pub(super) fn to_client(attributes: &mut Attributes) -> Result<(), Refusal> {
    rename(attributes, OWN, REGULAR).ok_or(Refusal::no_such_object())
}

fn rename(attributes: &mut Attributes, from: &str, to: &str) -> Option<()> {
    let name = attributes.get_mut(SERVICE).filter(|name| *name == from)?;
    to.clone_into(name);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(service: &str) -> Attributes {
        Attributes::from([
            (SERVICE.into(), service.into()),
            ("username".into(), REGULAR.into()),
        ])
    }

    #[test]
    fn only_the_service_attribute_changes_and_changes_back() {
        let mut attributes = named(REGULAR);
        to_write(&mut attributes).unwrap();
        assert_eq!(attributes, named(OWN));
        to_client(&mut attributes).unwrap();
        assert_eq!(attributes, named(REGULAR));
        to_search(&mut attributes);
        assert_eq!(attributes, named(OWN));
    }

    #[test]
    fn a_record_with_another_name_is_not_written_or_shown() {
        for name in ["", OWN, "another", "com.discord.libdiscord.storage.another"] {
            assert!(to_write(&mut named(name)).is_err(), "{name}");
        }
        for name in ["", REGULAR, "another"] {
            assert!(to_client(&mut named(name)).is_err(), "{name}");
        }
        assert!(to_write(&mut Attributes::new()).is_err());
    }
}
