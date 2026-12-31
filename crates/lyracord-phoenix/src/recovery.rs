//! Finds the builds again when `state.json` is missing or damaged.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::build::Record;
use crate::journal::Created;
use crate::notice::Notice;
use crate::state::{Folder, Shelf, State, Status, entries_of};
use crate::{Error, Version};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Recovery {
    pub found: usize,
    pub set_aside: Option<PathBuf>,
    /// Folders that look like builds and that this store may not have created.
    unproven: Vec<String>,
}

impl Recovery {
    pub fn notice(&self) -> Notice {
        Notice::Recovered {
            found: self.found,
            set_aside: self.set_aside.clone(),
        }
    }
}

impl Shelf {
    /// Works out a state from the folders. Only a build that can be used is entered, and a copy
    /// only if there is nothing better.
    pub fn scan(&self) -> Result<State, Error> {
        let mut state = State::default();
        let mut found = 0;
        let mut unproven = Vec::new();
        let mut usable = Vec::new();
        for path in entries_of(&self.folder)? {
            let real = fs::symlink_metadata(&path).is_ok_and(|found| found.is_dir());
            let name = path.file_name().and_then(|name| name.to_str());
            let (true, Some(name)) = (real, name) else {
                continue;
            };
            let name = name.to_owned();
            let created = Created::read(&path);
            let is_ours = created.is_some();
            let Some(record) = Record::read(&path) else {
                if is_ours {
                    let status = Status::Incomplete;
                    state.folders.push(Folder { name, status });
                }
                continue;
            };
            found += 1;
            // First, because a package may consist of nothing but the main binary.
            if !is_ours && record.is_reduced(&path, self.platform) {
                let status = Status::MainBinary;
                state.folders.push(Folder { name, status });
            } else if record.is_complete(&path) {
                usable.push((is_ours, record.sequence, record.version, name));
            } else if is_ours {
                let complete = created.is_some_and(|created| created.complete);
                let status = if complete {
                    Status::Complete
                } else {
                    Status::Incomplete
                };
                state.folders.push(Folder { name, status });
            } else {
                unproven.push(name);
            }
        }
        usable.sort();
        usable.reverse();
        let current = usable.first().map(|(.., version, name)| (*version, name));
        let other = |(.., version, _): &&(bool, u64, Version, String)| {
            current.is_some_and(|(current, _)| current != *version)
        };
        state.previous = usable.iter().find(other).map(|(.., name)| name.clone());
        state.current = current.map(|(_, name)| name.clone());
        for (is_ours, .., name) in usable {
            if !is_ours {
                unproven.push(name.clone());
            }
            if is_ours || state.is_selected(&name) {
                let status = Status::Complete;
                state.folders.push(Folder { name, status });
            }
        }
        state.recovery = Some(Recovery {
            found,
            set_aside: None,
            unproven,
        });
        Ok(state)
    }

    /// What to report about folders that nothing proves to be the store's.
    pub fn unproven(&self, recovery: &Recovery) -> Vec<Notice> {
        let folders = recovery.unproven.iter();
        folders
            .map(|name| Notice::Unproven(self.folder.join(name)))
            .collect()
    }
}
