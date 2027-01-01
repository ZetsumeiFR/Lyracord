//! Errors for the client.

use std::borrow::Cow;

/// An error for the client. It never says anything about a record.
#[derive(Debug)]
pub(crate) struct Refusal {
    pub(crate) name: Cow<'static, str>,
    pub(crate) text: &'static str,
}

impl Refusal {
    pub(crate) const fn new(name: &'static str, text: &'static str) -> Self {
        Self {
            name: Cow::Borrowed(name),
            text,
        }
    }

    pub(crate) const fn denied() -> Self {
        Self::new(
            "org.freedesktop.DBus.Error.AccessDenied",
            "Lyracord does not pass this on",
        )
    }

    pub(crate) const fn too_many() -> Self {
        Self::new(
            "org.freedesktop.DBus.Error.LimitsExceeded",
            "too many calls at once",
        )
    }

    pub(crate) const fn malformed() -> Self {
        Self::new(
            "org.freedesktop.DBus.Error.InvalidArgs",
            "the message cannot be understood",
        )
    }

    /// What the secret service says about a record that does not exist.
    pub(crate) const fn no_such_object() -> Self {
        Self::new(
            "org.freedesktop.Secret.Error.NoSuchObject",
            "there is no such object",
        )
    }
}
