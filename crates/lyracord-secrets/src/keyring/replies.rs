//! What the client gets to see of the keyring.

use std::collections::HashMap;

use zbus::{OwnedObjectPath, OwnedVariant};

use super::{
    guard::Guard,
    names::{self, Attributes},
    paths::{Place, place},
    requests::{COLLECTION, PROMPT, PROPERTIES},
};
use crate::{message::Message, refusal::Refusal, values};

/// What a reply holds that the client must not see as it is, or may name later.
#[derive(Clone, Copy)]
pub(crate) enum Reply {
    /// Unlocked and locked records.
    Found,
    /// Records of a collection.
    Items,
    ItemsProperty,
    AttributesProperty,
    /// All properties of a record or a collection.
    Properties,
    /// A new session, after a value.
    Session,
    /// A new object, and a prompt.
    Created,
    /// What is unlocked, and a prompt.
    Unlocked,
    Prompt,
    /// Nothing.
    Other,
}

type Values = HashMap<String, OwnedVariant>;

/// The reply of the secret service as the client gets it.
pub(crate) fn reply(
    message: Message,
    reply: Reply,
    service: &str,
    guard: &mut Guard<'_>,
) -> Result<Message, Refusal> {
    match reply {
        Reply::Found => {
            let (mut unlocked, mut locked) = values::read(&message)?;
            keep_own(&mut unlocked, service, guard)?;
            keep_own(&mut locked, service, guard)?;
            return values::write(message, &(unlocked, locked));
        }
        Reply::Items => {
            let mut items = values::read(&message)?;
            keep_own(&mut items, service, guard)?;
            return values::write(message, &items);
        }
        Reply::ItemsProperty => {
            let items = own_items(values::read(&message)?, service, guard)?;
            return values::write(message, &items);
        }
        Reply::AttributesProperty => {
            let attributes = renamed(values::read(&message)?)?;
            return values::write(message, &attributes);
        }
        Reply::Properties => {
            let mut properties: Values = values::read(&message)?;
            for_client(&mut properties, service, guard)?;
            return values::write(message, &properties);
        }
        Reply::Session => {
            let (_, session): (OwnedVariant, OwnedObjectPath) = values::read(&message)?;
            guard.made(&session);
        }
        Reply::Created => {
            let (object, prompt): (OwnedObjectPath, OwnedObjectPath) = values::read(&message)?;
            guard.made(&object);
            guard.made(&prompt);
        }
        Reply::Unlocked => {
            let (_, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = values::read(&message)?;
            guard.made(&prompt);
        }
        Reply::Prompt => guard.made(&values::read::<OwnedObjectPath>(&message)?),
        Reply::Other => {}
    }
    Ok(message)
}

/// A signal as the client gets it, or nothing when it is about a record of another program. What
/// cannot be understood is left out, too.
pub(crate) fn signal(message: Message, guard: &mut Guard<'_>) -> Option<Message> {
    let service = message.sender.clone()?;
    guard.is_service(&service).ok()?;
    let path = message.path.as_deref()?;
    match (message.interface.as_deref()?, message.member.as_deref()?) {
        (COLLECTION, "ItemCreated" | "ItemChanged") => {
            let item: OwnedObjectPath = values::read(&message).ok()?;
            guard.concerns(&service, &item).then_some(message)
        }
        // The service cannot tell any more whose record it was.
        (COLLECTION, "ItemDeleted") => {
            let item: OwnedObjectPath = values::read(&message).ok()?;
            guard.deleted(&item).then_some(message)
        }
        (PROPERTIES, "PropertiesChanged") => {
            let (interface, mut changed, others): (String, Values, Vec<String>) =
                values::read(&message).ok()?;
            if place(path) == Place::Item && !guard.own(&service).ok()?.contains(path) {
                return None;
            }
            for_client(&mut changed, &service, guard).ok()?;
            values::write(message, &(interface, changed, others)).ok()
        }
        (PROMPT, "Completed") => {
            guard.ended(path);
            Some(message)
        }
        (
            "org.freedesktop.Secret.Service",
            "CollectionCreated" | "CollectionDeleted" | "CollectionChanged",
        ) => Some(message),
        _ => None,
    }
}

fn for_client(
    properties: &mut Values,
    service: &str,
    guard: &mut Guard<'_>,
) -> Result<(), Refusal> {
    if let Some(attributes) = properties.get_mut("Attributes") {
        *attributes = renamed(attributes.clone())?;
    }
    if let Some(items) = properties.get_mut("Items") {
        *items = own_items(items.clone(), service, guard)?;
    }
    Ok(())
}

fn renamed(value: OwnedVariant) -> Result<OwnedVariant, Refusal> {
    let mut attributes = Attributes::try_from(value).map_err(|_| Refusal::malformed())?;
    names::to_client(&mut attributes)?;
    values::owned(attributes)
}

fn own_items(
    value: OwnedVariant,
    service: &str,
    guard: &mut Guard<'_>,
) -> Result<OwnedVariant, Refusal> {
    let items = Vec::<OwnedObjectPath>::try_from(value);
    let mut items = items.map_err(|_| Refusal::malformed())?;
    keep_own(&mut items, service, guard)?;
    values::owned(items)
}

fn keep_own(
    items: &mut Vec<OwnedObjectPath>,
    service: &str,
    guard: &mut Guard<'_>,
) -> Result<(), Refusal> {
    if !items.is_empty() {
        let own = guard.own(service)?;
        items.retain(|item| own.contains(item.as_str()));
    }
    Ok(())
}
