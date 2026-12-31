//! Changes to the store. Each one enters `state.json` before it touches a build, and leaves the
//! decision whether a file may be deleted to `ownership`.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use crate::build::{Build, RECORD, Record};
use crate::journal::Created;
use crate::notice::Notice;
use crate::ownership;
use crate::state::{Folder, Shelf, State, Status};
use crate::store::OldBuilds;
use crate::{Error, Sha256, Version, checkpoint};

/// The state of one platform while this process may change it.
#[derive(Debug)]
pub(crate) struct Ledger {
    shelf: Shelf,
    state: State,
    /// The bytes of `state.json` as this process read or wrote them last.
    known: Option<Vec<u8>>,
    notices: Vec<Notice>,
    _lock: File,
}

impl Ledger {
    pub fn open(shelf: Shelf) -> Result<Self, Error> {
        fs::create_dir_all(&shelf.folder).map_err(Error::at(&shelf.folder))?;
        let lock = shelf.lock()?;
        shelf.remove_unfinished_states()?;
        let (state, known) = shelf.load_or_recover()?;
        Ok(Self {
            shelf,
            state,
            known,
            notices: Vec::new(),
            _lock: lock,
        })
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.shelf.folder.join(name)
    }

    /// The name and the build of a usable complete build with these contents.
    pub fn find(&self, package: Sha256) -> Option<(String, Build)> {
        let mut complete = self
            .state
            .folders
            .iter()
            .filter(|folder| folder.status == Status::Complete);
        complete.find_map(|folder| {
            let build = self.build(&folder.name)?;
            (build.package_sha256() == package).then(|| (folder.name.clone(), build))
        })
    }

    fn build(&self, name: &str) -> Option<Build> {
        Build::read(self.shelf.platform, self.path(name))
    }

    /// Creates an empty folder that belongs to the store.
    pub fn create_folder(&mut self, version: Version, package: Sha256) -> Result<String, Error> {
        let name = self.shelf.free_name(version, &package.to_string());
        self.state.folders.push(Folder {
            name: name.clone(),
            status: Status::Claimed,
        });
        self.save()?;
        let path = self.path(&name);
        fs::create_dir(&path).map_err(Error::at(&path))?;
        checkpoint::reached();
        self.set_status(&name, Status::Incomplete)?;
        Ok(name)
    }

    pub fn next_sequence(&self) -> u64 {
        let records = self.state.folders.iter();
        let records = records.filter_map(|folder| Record::read(&self.path(&folder.name)));
        records.map(|record| record.sequence + 1).max().unwrap_or(1)
    }

    /// Makes a finished build the current one, in one step.
    pub fn select(&mut self, name: &str) -> Result<(), Error> {
        let version = self.build(name).map(|build| build.version());
        let former = [self.state.current.clone(), self.state.previous.clone()];
        let other = former.into_iter().flatten().find(|former| {
            let build = self.build(former);
            build.is_some_and(|build| Some(build.version()) != version)
        });
        let before = self.state.clone();
        self.state.current = Some(name.to_owned());
        self.state.previous = other;
        self.state.set_status(name, Status::Complete);
        if self.state == before {
            return Ok(());
        }
        self.save()
    }

    /// Finishes what an earlier process had begun. Removes no complete build.
    pub fn finish_leftovers(&mut self) -> Result<(), Error> {
        if self.state.recovery.is_some() {
            return Ok(());
        }
        for Folder { name, status } in self.state.folders.clone() {
            match status {
                Status::Complete | Status::MainBinary => {}
                _ if self.is_whole(&name) => {
                    self.set_status(&name, Status::Complete)?;
                }
                Status::Claimed | Status::Incomplete | Status::Removing => self.remove(&name)?,
                Status::Retiring => self.reduce(&name)?,
            }
        }
        Ok(())
    }

    /// Whether the build was finished and nothing of it was removed yet. Then it is usable, whatever
    /// the state says: the process may have been killed just before the next change, or the state
    /// file may be older than the build.
    fn is_whole(&self, name: &str) -> bool {
        let path = self.path(name);
        Created::read(&path).is_some_and(|created| created.complete)
            && Record::read(&path).is_some_and(|record| record.is_complete(&path))
    }

    /// Retires the complete builds that are neither current nor previous.
    pub fn retire(&mut self, old_builds: OldBuilds) -> Result<(), Error> {
        if self.state.recovery.is_some() {
            return Ok(());
        }
        for Folder { name, status } in self.state.folders.clone() {
            if status != Status::Complete || self.state.is_selected(&name) {
                continue;
            }
            if old_builds == OldBuilds::KeepMainBinary && self.is_only_copy(&name) {
                self.set_status(&name, Status::Retiring)?;
                self.reduce(&name)?;
            } else {
                self.set_status(&name, Status::Removing)?;
                self.remove(&name)?;
            }
        }
        Ok(())
    }

    /// Ends the session with what the user should know.
    pub fn close(mut self) -> Result<Vec<Notice>, Error> {
        if let Some(recovery) = self.state.recovery.take() {
            self.save()?;
            self.notices.push(recovery.notice());
            self.notices.extend(self.shelf.unproven(&recovery));
        }
        Ok(self.notices)
    }

    /// Whether the main binary is there and not kept in another folder as well.
    fn is_only_copy(&self, name: &str) -> bool {
        let Some(package) = self.build(name).map(|build| build.package_sha256()) else {
            return false;
        };
        let mut others = self.state.folders.iter().filter(|other| {
            other.name != name && matches!(other.status, Status::Complete | Status::MainBinary)
        });
        !others.any(|other| {
            self.build(&other.name)
                .is_some_and(|build| build.package_sha256() == package)
        })
    }

    /// Removes a build that is not needed, as far as the store may, and forgets it.
    pub fn remove(&mut self, name: &str) -> Result<(), Error> {
        let path = self.path(name);
        match ownership::remove_build(&path) {
            Ok(true) => {}
            Ok(false) => self.notices.push(Notice::ForeignFiles(path)),
            Err(error) => {
                self.not_removed(path, &error);
                return Ok(());
            }
        }
        self.state.folders.retain(|folder| folder.name != name);
        self.save()
    }

    /// Reduces a build to its main binary, as far as the store may, and never touches it again.
    fn reduce(&mut self, name: &str) -> Result<(), Error> {
        let path = self.path(name);
        let main = Path::new(self.shelf.platform.main_binary());
        if let Err(error) = ownership::reduce_build(&path, &[main, Path::new(RECORD)]) {
            self.not_removed(path, &error);
            return Ok(());
        }
        if Record::read(&path).is_some_and(|record| record.has_more_than(&path, main)) {
            self.notices.push(Notice::ForeignFiles(path));
        }
        self.set_status(name, Status::MainBinary)
    }

    /// The folder stays entered as it is, and the next fetch tries again.
    fn not_removed(&mut self, path: PathBuf, error: &Error) {
        let cause = std::error::Error::source(error);
        let reason = cause.map_or_else(|| error.to_string(), ToString::to_string);
        self.notices.push(Notice::NotRemoved { path, reason });
    }

    fn set_status(&mut self, name: &str, status: Status) -> Result<(), Error> {
        if self.state.status(name) == Some(status) {
            return Ok(());
        }
        self.state.set_status(name, status);
        self.save()
    }

    fn save(&mut self) -> Result<(), Error> {
        let aside = self.shelf.save(&self.state, &mut self.known)?;
        self.notices.extend(aside.map(Notice::SetAside));
        Ok(())
    }
}
