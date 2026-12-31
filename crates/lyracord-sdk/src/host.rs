//! What a plugin can ask of Lyracord.
//!
//! In `cargo test` there is no Lyracord: settings are `None`, storage refuses, and the log goes
//! to standard error.

#[cfg(not(target_arch = "wasm32"))]
mod imports {
    pub(super) fn setting(_key: &str) -> Option<String> {
        None
    }
    pub(super) fn log(message: &str) {
        eprintln!("{message}");
    }
    pub(super) fn storage_get(_key: &str) -> Result<Option<Vec<u8>>, ()> {
        Err(())
    }
    pub(super) fn storage_set(_key: &str, _value: &[u8]) -> Result<(), ()> {
        Err(())
    }
    pub(super) fn storage_remove(_key: &str) -> Result<(), ()> {
        Err(())
    }
}
#[cfg(target_arch = "wasm32")]
use crate::runtime::bindings::lyracord::plugin::host as imports;

/// Writes one line to Lyracord's log: at most 200 characters, and ten lines a second.
///
/// Lyracord keeps private data out of its log. Once the plugin was given an event, a setting or
/// stored data, the log shows a fixed text instead of the line. `lyracord plugin check` shows
/// every line.
pub fn log(message: &str) {
    imports::log(message);
}

/// The types a setting can have: `bool`, `i64` and `String`.
#[diagnostic::on_unimplemented(
    message = "a setting cannot be read as `{Self}`",
    note = "use `bool`, `i64` for whole numbers, or `String` for texts and choices"
)]
pub trait SettingType: sealed::Parse {}
impl SettingType for bool {}
impl SettingType for i64 {}
impl SettingType for String {}

mod sealed {
    /// A setting arrives as JSON.
    pub trait Parse: Sized {
        fn parse(text: &str) -> Option<Self>;
    }
    impl Parse for bool {
        fn parse(text: &str) -> Option<Self> {
            text.parse().ok()
        }
    }
    impl Parse for i64 {
        fn parse(text: &str) -> Option<Self> {
            text.parse().ok()
        }
    }
    impl Parse for String {
        fn parse(text: &str) -> Option<Self> {
            serde_json::from_str(text).ok()
        }
    }
}

/// The values the user chose.
pub mod settings {
    use super::{SettingType, imports, log};

    /// The user's choice, or the default from `plugin.toml`.
    ///
    /// `None` when `plugin.toml` has no such setting, when it has another type, or when the
    /// settings file holds a value that is not allowed. The log then names the setting.
    pub fn get<T: SettingType>(key: &str) -> Option<T> {
        let value = imports::setting(key).and_then(|text| T::parse(&text));
        if value.is_none() {
            log(&format!("no usable value for the setting {key:?}"));
        }
        value
    }
}

/// Data that stays when Discord is closed. Needs the permission `storage`.
///
/// A key and its value may have 64 KiB together, and everything together 1 MiB in 1,024 keys.
pub mod storage {
    use super::{StorageError, imports};

    /// # Errors
    /// See [`StorageError`].
    pub fn get(key: &str) -> Result<Option<Vec<u8>>, StorageError> {
        imports::storage_get(key).map_err(|()| StorageError)
    }

    /// # Errors
    /// See [`StorageError`]. The old value stays then.
    pub fn set(key: &str, value: &[u8]) -> Result<(), StorageError> {
        imports::storage_set(key, value).map_err(|()| StorageError)
    }

    /// # Errors
    /// See [`StorageError`].
    pub fn remove(key: &str) -> Result<(), StorageError> {
        imports::storage_remove(key).map_err(|()| StorageError)
    }
}

/// Lyracord refused the call and does not say which of these it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("storage refused: no permission, more than 64 KiB at once, or more than 1 MiB in total")]
pub struct StorageError;
