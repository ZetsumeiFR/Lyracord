//! Takes the place of `sign_in` where `lyracord launch` does not start the client yet.

use std::process::Command;

use lyracord_core::paths::Paths;
use thiserror::Error;

#[derive(Debug, Error)]
#[error("this system is not supported")]
pub struct Missing;

impl Missing {
    pub fn is_safe_beside_regular(&self) -> bool {
        false
    }
}

pub struct SignIn {
    pub missing: Option<Missing>,
}

impl SignIn {
    pub fn start(_: &Paths) -> Self {
        Self {
            missing: Some(Missing),
        }
    }

    pub fn give_to(&self, _: &mut Command) {}

    pub fn explain_once(&self, _: &Paths, _: bool) {}
}
