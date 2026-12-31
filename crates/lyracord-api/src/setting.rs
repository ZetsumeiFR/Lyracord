use thiserror::Error;

use crate::SettingKey;

/// The value of one setting. A choice is held as the `value` of its [`ChoiceOption`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingValue {
    Bool(bool),
    Integer(i64),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChoiceOption {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingKind {
    Bool {
        default: bool,
    },
    /// Both bounds are allowed values.
    Integer {
        default: i64,
        min: i64,
        max: i64,
    },
    Text {
        default: String,
    },
    Choice {
        default: String,
        options: Vec<ChoiceOption>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingSpec {
    pub key: SettingKey,
    pub label: String,
    pub description: String,
    pub kind: SettingKind,
    /// A change takes effect only at the next start of Discord.
    pub needs_restart: bool,
}

/// A schema that contradicts itself.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SchemaError {
    #[error("setting {key} is declared twice")]
    DuplicateKey { key: SettingKey },
    #[error("setting {key} has a minimum above its maximum")]
    EmptyRange { key: SettingKey },
    #[error("setting {key} lists the option {value:?} twice")]
    DuplicateOption { key: SettingKey, value: String },
    #[error("the default of setting {key} is not one of its allowed values")]
    BadDefault { key: SettingKey },
}

/// A value that does not fit the schema.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SettingError {
    #[error("there is no setting {key}")]
    Unknown { key: SettingKey },
    #[error("setting {key} must be {expected}")]
    WrongType {
        key: SettingKey,
        expected: &'static str,
    },
    #[error("setting {key} must be between {min} and {max}")]
    OutOfRange { key: SettingKey, min: i64, max: i64 },
    #[error("setting {key} must be one of its listed options")]
    NotAnOption { key: SettingKey },
    #[error("setting {key} is stored more than once; choose a value again")]
    Repeated { key: SettingKey },
}

impl SettingSpec {
    pub fn default_value(&self) -> SettingValue {
        match &self.kind {
            SettingKind::Bool { default } => SettingValue::Bool(*default),
            SettingKind::Integer { default, .. } => SettingValue::Integer(*default),
            SettingKind::Text { default } | SettingKind::Choice { default, .. } => {
                SettingValue::Text(default.clone())
            }
        }
    }

    /// The error for a value of the wrong type.
    pub fn wrong_type(&self) -> SettingError {
        SettingError::WrongType {
            key: self.key.clone(),
            expected: match self.kind {
                SettingKind::Bool { .. } => "true or false",
                SettingKind::Integer { .. } => "a whole number",
                SettingKind::Text { .. } | SettingKind::Choice { .. } => "text",
            },
        }
    }

    /// # Errors
    /// When the value has the wrong type or lies outside what the setting allows.
    pub fn check(&self, value: &SettingValue) -> Result<(), SettingError> {
        match (&self.kind, value) {
            (SettingKind::Bool { .. }, SettingValue::Bool(_))
            | (SettingKind::Text { .. }, SettingValue::Text(_)) => Ok(()),
            (SettingKind::Integer { min, max, .. }, SettingValue::Integer(number)) => {
                if (min..=max).contains(&number) {
                    Ok(())
                } else {
                    Err(SettingError::OutOfRange {
                        key: self.key.clone(),
                        min: *min,
                        max: *max,
                    })
                }
            }
            (SettingKind::Choice { options, .. }, SettingValue::Text(text)) => {
                if options.iter().any(|option| option.value == *text) {
                    Ok(())
                } else {
                    Err(SettingError::NotAnOption {
                        key: self.key.clone(),
                    })
                }
            }
            (
                SettingKind::Bool { .. }
                | SettingKind::Integer { .. }
                | SettingKind::Text { .. }
                | SettingKind::Choice { .. },
                SettingValue::Bool(_) | SettingValue::Integer(_) | SettingValue::Text(_),
            ) => Err(self.wrong_type()),
        }
    }

    fn validate(&self) -> Result<(), SchemaError> {
        let key = || self.key.clone();
        match &self.kind {
            SettingKind::Integer { min, max, .. } if min > max => {
                return Err(SchemaError::EmptyRange { key: key() });
            }
            SettingKind::Choice { options, .. } => {
                for (index, option) in options.iter().enumerate() {
                    if options[..index].iter().any(|one| one.value == option.value) {
                        return Err(SchemaError::DuplicateOption {
                            key: key(),
                            value: option.value.clone(),
                        });
                    }
                }
            }
            SettingKind::Bool { .. } | SettingKind::Integer { .. } | SettingKind::Text { .. } => {}
        }
        self.check(&self.default_value())
            .map_err(|_| SchemaError::BadDefault { key: key() })
    }
}

/// The settings a plugin offers, in the order they are shown. Every key is unique and every
/// default is allowed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsSchema(Vec<SettingSpec>);

impl SettingsSchema {
    /// # Errors
    /// When a setting contradicts itself or another one.
    pub fn new(specs: Vec<SettingSpec>) -> Result<Self, SchemaError> {
        for (index, spec) in specs.iter().enumerate() {
            if specs[..index].iter().any(|one| one.key == spec.key) {
                return Err(SchemaError::DuplicateKey {
                    key: spec.key.clone(),
                });
            }
            spec.validate()?;
        }
        Ok(Self(specs))
    }

    pub fn specs(&self) -> &[SettingSpec] {
        &self.0
    }

    /// # Errors
    /// When the schema has no such setting.
    pub fn get(&self, key: &SettingKey) -> Result<&SettingSpec, SettingError> {
        self.0
            .iter()
            .find(|spec| spec.key == *key)
            .ok_or_else(|| SettingError::Unknown { key: key.clone() })
    }

    /// # Errors
    /// When the setting does not exist or does not allow the value.
    pub fn check(&self, key: &SettingKey, value: &SettingValue) -> Result<(), SettingError> {
        self.get(key)?.check(value)
    }
}
