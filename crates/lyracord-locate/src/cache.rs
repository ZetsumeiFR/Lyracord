//! Answers kept for the next start, one file for each build.
//!
//! Only `Ready` answers are kept, because only they can be checked against the image. Each one has
//! a digest over what it depends on: the rules of the search, site, version of the locator, processor,
//! build id, the places and the code at them. The digest is computed anew from the live image before an answer is used,
//! so a file that is stale, damaged or from another build costs a new search and nothing else.
//!
//! One process writes at a time, under a lock that ends with the process, and the file is replaced
//! as a whole. A process that finds the lock taken does not wait: it keeps its answers to itself.

use std::collections::BTreeMap;
use std::fs::{self, File, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use lyracord_image::{Address, Architecture, Function, Image};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Locator, Place, Places};

/// The form of the file.
const SCHEMA_VERSION: u32 = 1;

/// Changes with every source file that decides an answer, those of the reader included. The build
/// script computes it, so that nobody has to remember it.
const RULES: &str = env!("LYRACORD_SEARCH_RULES");

/// Far more than eight sites need.
const LARGEST_FILE: u64 = 1 << 20;

/// A folder for answers. It holds addresses in the client and nothing about the user.
#[derive(Clone, Debug)]
pub struct Cache {
    folder: PathBuf,
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Known {
    schema_version: u32,
    sites: BTreeMap<String, Entry>,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    places: BTreeMap<String, StoredPlace>,
    digest: String,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum StoredPlace {
    Hook { start: u64, end: u64 },
    Call { start: u64, end: u64 },
    Data { start: u64 },
}

impl From<Place> for StoredPlace {
    fn from(place: Place) -> Self {
        match place {
            Place::Hook(Function { start, end }) => Self::Hook {
                start: start.0,
                end: end.0,
            },
            Place::Call(Function { start, end }) => Self::Call {
                start: start.0,
                end: end.0,
            },
            Place::Data(start) => Self::Data { start: start.0 },
        }
    }
}

impl From<&StoredPlace> for Place {
    fn from(place: &StoredPlace) -> Self {
        let function = |start, end| Function {
            start: Address(start),
            end: Address(end),
        };
        match *place {
            StoredPlace::Hook { start, end } => Self::Hook(function(start, end)),
            StoredPlace::Call { start, end } => Self::Call(function(start, end)),
            StoredPlace::Data { start } => Self::Data(Address(start)),
        }
    }
}

/// What tells one search from another, besides its answer.
struct Origin<'a> {
    rules: &'a str,
    processor: &'a str,
    build_id: &'a [u8],
}

impl<'a> Origin<'a> {
    fn new(image: &'a Image) -> Option<Self> {
        Some(Self {
            rules: RULES,
            processor: processor(image),
            build_id: image.build_id()?,
        })
    }
}

impl Cache {
    /// The folder is created when there is something to keep. It should be used for nothing else.
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
        }
    }

    /// `None` without a build id: nothing would tell this build from the next one.
    fn file(&self, image: &Image) -> Option<PathBuf> {
        let id = image.build_id().filter(|id| !id.is_empty())?;
        let name = format!("{}-{}.json", processor(image), hex(id));
        Some(self.folder.join(name))
    }

    /// Whatever cannot be read is as good as absent: the search that follows replaces it.
    pub(crate) fn load(&self, image: &Image) -> Known {
        self.file(image)
            .and_then(|path| read(&path))
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .filter(|known: &Known| known.schema_version == SCHEMA_VERSION)
            .unwrap_or_default()
    }

    pub(crate) fn save<'a>(
        &self,
        image: &Image,
        ready: impl Iterator<Item = (&'a Locator, &'a Places)>,
    ) -> io::Result<()> {
        let Some(path) = self.file(image) else {
            return Ok(());
        };
        let known = Known {
            schema_version: SCHEMA_VERSION,
            sites: ready
                .filter_map(|(locator, places)| {
                    let entry = Entry::new(locator, places, image)?;
                    Some((locator.site().as_str().to_owned(), entry))
                })
                .collect(),
        };
        let content = serde_json::to_vec(&known)?;
        fs::create_dir_all(&self.folder)?;
        let lock = File::create(self.folder.join("lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(()),
            Err(TryLockError::Error(error)) => return Err(error),
        }
        let unfinished = self.folder.join("unfinished");
        let mut file = File::create(&unfinished)?;
        file.write_all(&content)?;
        file.sync_all()?;
        fs::rename(unfinished, path)
    }
}

/// Another program may have put anything at the path; opening a pipe would wait for its other end.
fn read(path: &Path) -> Option<Vec<u8>> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > LARGEST_FILE {
        return None;
    }
    fs::read(path).ok()
}

impl Known {
    /// The kept places of a site, if they still are what the image has.
    pub(crate) fn places(&self, locator: &Locator, image: &Image) -> Option<Places> {
        let entry = self.sites.get(locator.site().as_str())?;
        let places = entry
            .places
            .iter()
            .fold(Places::default(), |places, (name, place)| {
                places.with(name, place.into())
            });
        let digest = digest(&Origin::new(image)?, locator, &places, image)?;
        (digest == entry.digest).then_some(places)
    }
}

impl Entry {
    fn new(locator: &Locator, places: &Places, image: &Image) -> Option<Self> {
        Some(Self {
            places: places
                .iter()
                .map(|(name, place)| (name.to_owned(), place.into()))
                .collect(),
            digest: digest(&Origin::new(image)?, locator, places, image)?,
        })
    }
}

/// `None` when a place is not in the image: a function that is none, or data the image has nothing
/// at. An image from a file has nothing at variables that start as zero.
fn digest(
    origin: &Origin<'_>,
    locator: &Locator,
    places: &Places,
    image: &Image,
) -> Option<String> {
    let mut digest = Sha256::new();
    let mut part = |bytes: &[u8]| {
        digest.update((bytes.len() as u64).to_le_bytes());
        digest.update(bytes);
    };
    part(origin.rules.as_bytes());
    part(origin.processor.as_bytes());
    part(origin.build_id);
    part(locator.site().as_str().as_bytes());
    part(&locator.version().to_le_bytes());
    for (name, place) in places.iter() {
        part(name.as_bytes());
        match place {
            Place::Hook(function) | Place::Call(function) => {
                if image.function_at(function.start) != Some(function) {
                    return None;
                }
                let is_hook = matches!(place, Place::Hook(_));
                part(if is_hook { b"hook" } else { b"call" });
                let Function { start, end } = function;
                part(&start.0.to_le_bytes());
                let length = usize::try_from(end.0.checked_sub(start.0)?).ok()?;
                part(image.bytes(start, length)?);
            }
            Place::Data(address) => {
                let is_there =
                    image.memory_address(address).is_some() || image.bytes(address, 1).is_some();
                if !is_there {
                    return None;
                }
                part(b"data");
                part(&address.0.to_le_bytes());
            }
        }
    }
    Some(hex(&digest.finalize()))
}

fn processor(image: &Image) -> &'static str {
    match image.architecture() {
        Architecture::X86_64 => "x86_64",
        Architecture::Arm64 => "arm64",
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use lyracord_api::SiteId;

    use super::*;

    /// A cache from before a correction of the search, or of another build, is searched again.
    #[test]
    fn an_answer_counts_only_where_it_was_found() {
        let program = std::env::current_exe().expect("this program has a file");
        let image = Image::open(program).expect("this program is a valid image");
        let locator = Locator::not_implemented(SiteId::Typing);
        let places = Places::default().call("first", image.functions()[0]);
        let digest = |rules, processor, build_id| {
            let origin = Origin {
                rules,
                processor,
                build_id,
            };
            super::digest(&origin, &locator, &places, &image).expect("a digest")
        };
        let own = digest(RULES, "x86_64", b"id");
        assert_eq!(digest(RULES, "x86_64", b"id"), own);
        assert_ne!(digest("older rules", "x86_64", b"id"), own);
        assert_ne!(digest(RULES, "arm64", b"id"), own);
        assert_ne!(digest(RULES, "x86_64", b"other"), own);
    }
}
