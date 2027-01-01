//! Reading and writing the bodies of messages.

use serde::{Serialize, de::DeserializeOwned};
use zbus::{
    DynamicType, ObjectPath, OwnedVariant, Type, Variant,
    wire::{serialized::Data, to_bytes},
};

use crate::{message::Message, refusal::Refusal};

/// The most that is read into values, which need more memory than their bytes. It is enough for
/// more than ten thousand records.
pub(crate) const MOST: usize = 1024 * 1024;

/// Whether the arguments of a message have this type.
pub(crate) fn has_type<T: Type>(message: &Message) -> Result<(), Refusal> {
    match message.signature == T::SIGNATURE.to_string() {
        true => Ok(()),
        false => Err(Refusal::malformed()),
    }
}

/// The body of a message, which has to be of this type and nothing more.
pub(crate) fn read<T: DeserializeOwned + Type>(message: &Message) -> Result<T, Refusal> {
    has_type::<T>(message)?;
    read_part(message, message.body())
}

/// The value that fills these bytes of a message.
pub(crate) fn read_part<T: DeserializeOwned + Type>(
    message: &Message,
    bytes: &[u8],
) -> Result<T, Refusal> {
    if bytes.len() > MOST {
        return Err(Refusal::malformed());
    }
    match Data::new(bytes, message.context()).deserialize() {
        Ok((value, length)) if length == bytes.len() => Ok(value),
        _ => Err(Refusal::malformed()),
    }
}

/// A secret as the service passes it: session, parameters, value and content type. It is only
/// looked at where it is, and never copied.
type Secret<'a> = (ObjectPath<'a>, &'a [u8], &'a [u8], &'a str);

/// The session of a secret that fills the body.
pub(crate) fn session(message: &Message) -> Result<String, Refusal> {
    let data = Data::new(message.body(), message.context());
    match data.deserialize::<Secret<'_>>() {
        Ok(((session, ..), length)) if length == message.body().len() => Ok(session.to_string()),
        _ => Err(Refusal::malformed()),
    }
}

/// The session of a secret that fills the rest of a body together with a flag.
pub(crate) fn session_before_flag(message: &Message, rest: &[u8]) -> Result<String, Refusal> {
    let data = Data::new(rest, message.context());
    match data.deserialize::<(Secret<'_>, bool)>() {
        Ok((((session, ..), _), length)) if length == rest.len() => Ok(session.to_string()),
        _ => Err(Refusal::malformed()),
    }
}

/// The same message with another body.
pub(crate) fn write<T: Serialize + DynamicType>(
    message: Message,
    value: &T,
) -> Result<Message, Refusal> {
    let body = to_bytes(message.context(), value).map_err(|_| Refusal::malformed())?;
    let replaced = message.body().len();
    message
        .with_start(body.bytes(), replaced)
        .map_err(|_| Refusal::malformed())
}

/// A value of its own type inside one of any type.
pub(crate) fn owned<'v>(value: impl Into<Variant<'v>>) -> Result<OwnedVariant, Refusal> {
    OwnedVariant::try_from(value.into()).map_err(|_| Refusal::malformed())
}
