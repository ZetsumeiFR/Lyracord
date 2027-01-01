//! What the client may ask the secret service for. Everything that is not here is refused.

use std::collections::HashMap;

use zbus::{OwnedObjectPath, OwnedVariant, wire::to_bytes};

use super::{
    guard::Guard,
    names::{self, Attributes},
    paths::Place,
    replies::Reply,
};
use crate::{message::Message, refusal::Refusal, values};

const SERVICE: &str = "org.freedesktop.Secret.Service";
pub(super) const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const ITEM: &str = "org.freedesktop.Secret.Item";
const SESSION: &str = "org.freedesktop.Secret.Session";
pub(super) const PROMPT: &str = "org.freedesktop.Secret.Prompt";
pub(super) const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const PEER: &str = "org.freedesktop.DBus.Peer";

const COLLECTION_LABEL: &str = "org.freedesktop.Secret.Collection.Label";
const ITEM_ATTRIBUTES: &str = "org.freedesktop.Secret.Item.Attributes";
/// `Type` is an addition of gnome-keyring.
const ITEM_PROPERTIES: [&str; 3] = [
    ITEM_ATTRIBUTES,
    "org.freedesktop.Secret.Item.Label",
    "org.freedesktop.Secret.Item.Type",
];

type Values = HashMap<String, OwnedVariant>;

/// The request as the secret service gets it, and what its reply will hold.
pub(crate) fn request(
    message: Message,
    service: &str,
    guard: &mut Guard<'_>,
) -> Result<(Message, Reply), Refusal> {
    if message.has_fds() {
        return Err(Refusal::malformed());
    }
    // Without an interface, the service would choose one by the name of the method.
    let (Some(path), Some(interface), Some(member)) =
        (&message.path, &message.interface, &message.member)
    else {
        return Err(Refusal::denied());
    };
    guard.is_service(service)?;
    let place = guard.accept(service, path)?;
    match (interface.as_str(), place, member.as_str()) {
        (PEER, Place::Service, "Ping" | "GetMachineId") => values::has_type::<()>(&message)?,

        (SERVICE, Place::Service, "OpenSession") => {
            values::read::<(String, OwnedVariant)>(&message)?;
            return Ok((message, Reply::Session));
        }
        (SERVICE, Place::Service, "ReadAlias") => {
            values::read::<String>(&message)?;
        }
        (SERVICE, Place::Service, "CreateCollection") => {
            return create_collection(message, service, guard);
        }
        (SERVICE, Place::Service, "SearchItems") => return search(message, Reply::Found),
        (COLLECTION, Place::Collection, "SearchItems") => return search(message, Reply::Items),
        // Unlocking a collection unlocks all of its records. It changes none of them, and the
        // client could not use its own without it.
        (SERVICE, Place::Service, "Unlock") => {
            for path in values::read::<Vec<OwnedObjectPath>>(&message)? {
                if !matches!(
                    guard.accept(service, &path)?,
                    Place::Collection | Place::Item
                ) {
                    return Err(Refusal::denied());
                }
            }
            return Ok((message, Reply::Unlocked));
        }
        (SERVICE, Place::Service, "GetSecrets") => {
            let (items, session) =
                values::read::<(Vec<OwnedObjectPath>, OwnedObjectPath)>(&message)?;
            guard.accept(service, &session)?;
            let own = guard.own(service)?;
            if items.iter().any(|item| !own.contains(item.as_str())) {
                return Err(Refusal::no_such_object());
            }
        }

        (COLLECTION, Place::Collection, "CreateItem") => {
            return create_item(message, service, guard);
        }

        (ITEM, Place::Item, "Delete") => {
            values::has_type::<()>(&message)?;
            return Ok((message, Reply::Prompt));
        }
        (ITEM, Place::Item, "GetSecret") => {
            let session = values::read::<OwnedObjectPath>(&message)?;
            guard.accept(service, &session)?;
        }
        (ITEM, Place::Item, "SetSecret") => {
            values::has_type::<(OwnedObjectPath, Vec<u8>, Vec<u8>, String)>(&message)?;
            guard.accept(service, &values::session(&message)?)?;
        }

        (SESSION, Place::Session, "Close") => {
            values::has_type::<()>(&message)?;
            guard.ended(path);
        }
        (PROMPT, Place::Prompt, "Dismiss") => values::has_type::<()>(&message)?,
        (PROMPT, Place::Prompt, "Prompt") => {
            values::read::<String>(&message)?;
        }

        (PROPERTIES, _, "Get") => {
            let (interface, name) = values::read::<(String, String)>(&message)?;
            let reply = match (has(place, &interface)?, name.as_str()) {
                (Place::Item, "Attributes") => Reply::AttributesProperty,
                (Place::Collection, "Items") => Reply::ItemsProperty,
                _ => Reply::Other,
            };
            return Ok((message, reply));
        }
        (PROPERTIES, _, "GetAll") => {
            let interface = values::read::<String>(&message)?;
            let reply = match has(place, &interface)? {
                Place::Item | Place::Collection => Reply::Properties,
                _ => Reply::Other,
            };
            return Ok((message, reply));
        }
        (PROPERTIES, _, "Set") => return set(message, place),

        // Deleting or locking a collection would do the same to the records of others in it, and
        // another default collection would hide them from their programs.
        _ => return Err(Refusal::denied()),
    }
    Ok((message, Reply::Other))
}

/// The place, when its object has the interface.
fn has(place: Place, interface: &str) -> Result<Place, Refusal> {
    let expected = match place {
        Place::Service => SERVICE,
        Place::Collection => COLLECTION,
        Place::Item => ITEM,
        Place::Session => SESSION,
        Place::Prompt => PROMPT,
        Place::Elsewhere => return Err(Refusal::denied()),
    };
    if interface == expected {
        Ok(place)
    } else {
        Err(Refusal::denied())
    }
}

fn search(message: Message, reply: Reply) -> Result<(Message, Reply), Refusal> {
    let mut attributes: Attributes = values::read(&message)?;
    names::to_search(&mut attributes);
    Ok((values::write(message, &attributes)?, reply))
}

fn create_collection(
    message: Message,
    service: &str,
    guard: &mut Guard<'_>,
) -> Result<(Message, Reply), Refusal> {
    let (properties, alias): (Values, String) = values::read(&message)?;
    // Other programs find their records through the alias.
    let is_free = match alias.as_str() {
        "" => true,
        "default" => !guard.has_default(service)?,
        _ => false,
    };
    if !is_free || properties.keys().any(|name| name != COLLECTION_LABEL) {
        return Err(Refusal::denied());
    }
    Ok((
        values::write(message, &(properties, alias))?,
        Reply::Created,
    ))
}

/// The service replaces a record that has all of the given attributes, and perhaps more. They
/// always contain the name of the copy, so it can only be a record of the copy.
fn create_item(
    message: Message,
    service: &str,
    guard: &mut Guard<'_>,
) -> Result<(Message, Reply), Refusal> {
    values::has_type::<(Values, (OwnedObjectPath, Vec<u8>, Vec<u8>, String), bool)>(&message)?;
    // The properties are an array of entries, which start at the first multiple of 8. The secret
    // follows at the next one, and stays as it is.
    let end = message
        .number(0)
        .ok_or_else(Refusal::malformed)?
        .saturating_add(8);
    let rest = end.next_multiple_of(8);
    if end > values::MOST || rest > message.body().len() {
        return Err(Refusal::malformed());
    }
    let mut properties: Values = values::read_part(&message, &message.body()[..end])?;
    let session = values::session_before_flag(&message, &message.body()[rest..])?;
    if properties
        .keys()
        .any(|name| !ITEM_PROPERTIES.contains(&name.as_str()))
    {
        return Err(Refusal::denied());
    }
    let attributes = properties
        .remove(ITEM_ATTRIBUTES)
        .ok_or(Refusal::denied())?;
    let mut attributes = Attributes::try_from(attributes).map_err(|_| Refusal::malformed())?;
    names::to_write(&mut attributes)?;
    guard.accept(service, &session)?;
    properties.insert(ITEM_ATTRIBUTES.to_owned(), values::owned(attributes)?);

    let start = to_bytes(message.context(), &properties).map_err(|_| Refusal::malformed())?;
    let mut start = start.bytes().to_vec();
    start.resize(start.len().next_multiple_of(8), 0);
    let message = message
        .with_start(&start, rest)
        .map_err(|_| Refusal::malformed())?;
    Ok((message, Reply::Created))
}

fn set(message: Message, place: Place) -> Result<(Message, Reply), Refusal> {
    let (interface, name, value): (String, String, OwnedVariant) = values::read(&message)?;
    let message = match (has(place, &interface)?, name.as_str()) {
        (Place::Item, "Attributes") => {
            let mut attributes = Attributes::try_from(value).map_err(|_| Refusal::malformed())?;
            names::to_write(&mut attributes)?;
            values::write(message, &(interface, name, values::owned(attributes)?))?
        }
        (Place::Item, "Label" | "Type") | (Place::Collection, "Label") => message,
        _ => return Err(Refusal::denied()),
    };
    Ok((message, Reply::Other))
}
