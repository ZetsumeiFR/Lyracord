//! Which requests to the keychain pass, and under which name.
//!
//! A request passes only when every part of it is one that the client is known to use for its own records. It then
//! names a record of this copy, whatever it named before. So no request can create, find, read, change or delete a
//! record under a name of the regular Discord, and what is not understood is refused.

/// What the client puts before the names of its records.
const CLIENTS: &str = "com.discord.libdiscord.storage.";
/// What comes before the names of the records here.
pub const OWN: &str = "dev.lyracord.phoenix.";

/// How the client's names end: after the folder of its installation, and `integrated` outside one.
pub const ENDINGS: [&str; 5] = [
    "integrated",
    "discord",
    "discordptb",
    "discordcanary",
    "discorddevelopment",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Add,
    Find,
    Update,
    Delete,
}

/// The parts of a request that the client uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Class,
    Service,
    Account,
    AccessGroup,
    DataProtection,
    ReturnData,
    ReturnAttributes,
    Secret,
    Accessible,
    Label,
    Description,
    Comment,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// Of the class of ordinary passwords.
    OrdinaryPassword,
    Text(String),
    Flag(bool),
    Data,
    Other,
}

/// Why a request does not pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It is about a record that is not the client's own. For this copy there is none.
    Foreign,
    /// It asks for the other keychain of macOS, which only programs with a certificate from Apple get. Without
    /// this library, macOS gives this copy the same answer.
    NoEntitlement,
    /// Something in it is not known.
    Unknown,
}

/// The name of the record that the request is about here. `None` stands for a key that is not known.
///
/// # Errors
/// When the request must not pass.
pub fn own_name(
    call: Call,
    request: &[(Option<Key>, Value)],
    code: &str,
) -> Result<String, Refusal> {
    if !request
        .iter()
        .all(|(key, value)| is_known(call, *key, value))
    {
        return Err(Refusal::Unknown);
    }
    let text = |wanted| {
        let mut found = request.iter().filter(|(key, _)| *key == Some(wanted));
        match (found.next(), found.next()) {
            (Some((_, Value::Text(text))), None) => Ok(text.as_str()),
            _ => Err(Refusal::Unknown),
        }
    };
    let service = text(Key::Service)?;
    text(Key::Account)?;
    let has = |wanted| request.contains(&wanted);
    if !has((Some(Key::Class), Value::OrdinaryPassword)) {
        return Err(Refusal::Unknown);
    }
    let asks_for_group = request
        .iter()
        .any(|(key, _)| *key == Some(Key::AccessGroup));
    if asks_for_group || has((Some(Key::DataProtection), Value::Flag(true))) {
        return Err(Refusal::NoEntitlement);
    }
    let ending = service.strip_prefix(CLIENTS);
    match ending.filter(|ending| ENDINGS.contains(ending)) {
        Some(ending) => Ok(name(code, ending)),
        None => Err(Refusal::Foreign),
    }
}

/// Whether the client uses this part in such a call.
fn is_known(call: Call, key: Option<Key>, value: &Value) -> bool {
    let Some(key) = key else { return false };
    match key {
        Key::Class => *value == Value::OrdinaryPassword,
        Key::Service | Key::Account | Key::AccessGroup => matches!(value, Value::Text(_)),
        Key::DataProtection => matches!(value, Value::Flag(_)),
        Key::ReturnData | Key::ReturnAttributes => {
            call == Call::Find && matches!(value, Value::Flag(_))
        }
        Key::Secret => call == Call::Add && *value == Value::Data,
        Key::Accessible | Key::Label | Key::Description | Key::Comment => {
            call == Call::Add && matches!(value, Value::Text(_))
        }
    }
}

/// Whether these are changes of a record that the client makes.
pub fn may_change(changes: &[(Option<Key>, Value)]) -> bool {
    !changes.is_empty()
        && changes.iter().all(|(key, value)| match key {
            Some(Key::Secret) => *value == Value::Data,
            Some(Key::Accessible | Key::Label | Key::Description | Key::Comment) => {
                matches!(value, Value::Text(_))
            }
            _ => false,
        })
}

/// The name of the records with this ending, in the copy with this code.
pub fn name(code: &str, ending: &str) -> String {
    format!("{OWN}{code}.{ending}")
}

#[cfg(test)]
mod tests;
