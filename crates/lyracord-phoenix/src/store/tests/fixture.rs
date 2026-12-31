use std::time::Duration;

use serde_json::{Value, json};
use tempfile::TempDir;

use std::fs;

use super::super::*;
use crate::journal::{FileStamp, FolderStamp, JOURNAL, Line};
use crate::test_support::{Reply, TestServer, compress};

pub const LINUX: Platform = Platform::LinuxX64;
/// The second file of `publish_with_data`.
pub const DATA: &str = "files/data";
const PACKAGE: &str = "/full.distro";

/// A store in a temporary folder that fetches from a local server.
pub struct Fixture {
    pub server: TestServer,
    pub folder: TempDir,
    pub store: Store,
}

impl Fixture {
    pub fn new() -> Self {
        let server = TestServer::start();
        let folder = tempfile::tempdir().unwrap();
        let store = Store {
            root: folder.path().join("store"),
            source: Source::for_test_server(&server, Duration::from_secs(10)),
        };
        Self {
            server,
            folder,
            store,
        }
    }

    pub fn manifest(&self, build: u32, package: &[u8]) -> Value {
        let digest = <[u8; 32]>::from(sha2::Sha256::digest(package));
        json!({
            "full": {
                "host_version": [2, 0, build],
                "package_sha256": Sha256::from(digest).to_string(),
                "package_size": package.len(),
                "url": self.server.url(PACKAGE),
            },
            "deltas": [],
        })
    }

    pub fn serve(&self, manifest: &Value, package: Reply) {
        self.server
            .serve("/manifest", Reply::ok(manifest.to_string()));
        self.server.serve(PACKAGE, package);
    }

    pub fn publish(&self, build: u32) {
        let package = package_with(LINUX, &build.to_string());
        self.serve(&self.manifest(build, &package), Reply::ok(package));
    }

    /// Like `publish`, with a second file in the package.
    pub fn publish_with_data(&self, build: u32) {
        let data = format!("data of {build}");
        let files = [(LINUX.main_binary(), &*build.to_string()), (DATA, &data)];
        let package = package_of_files(&files);
        self.serve(&self.manifest(build, &package), Reply::ok(package));
    }

    pub fn fetch(&self) -> Result<Fetched, Error> {
        self.store.fetch(LINUX, OldBuilds::Remove)
    }

    /// The build numbers that the store offers, after checking that each main binary is right.
    pub fn builds(&self) -> Vec<String> {
        let builds = self.store.builds(LINUX).unwrap();
        let check = |build: Build| {
            let version = build.version().to_string();
            let number = version.strip_prefix("2.0.").unwrap().to_owned();
            assert_eq!(fs::read_to_string(build.main_binary()).unwrap(), number);
            number
        };
        builds.into_iter().map(check).collect()
    }

    /// Everything in the platform's folder except the lock and the state. A build's folder is
    /// shown without the package hash.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(self.shelf())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name != "lock" && name != "state.json")
            .map(|name| name.split('-').next().unwrap().to_owned())
            .collect();
        names.sort();
        names
    }

    pub fn shelf(&self) -> PathBuf {
        self.folder.path().join("store/linux-x64")
    }

    /// Copies the store, for `restore`.
    pub fn snapshot(&self) {
        copy_folder(
            &self.folder.path().join("store"),
            &self.folder.path().join("snapshot"),
        );
    }

    /// Puts the store back to the last snapshot, as if it had never changed.
    pub fn restore(&self) {
        self.restore_as_copy();
        for entry in fs::read_dir(self.shelf()).unwrap() {
            let path = entry.unwrap().path();
            if path.join(JOURNAL).is_file() {
                stamp_again(&path);
            }
        }
    }

    /// Replaces the store by a plain copy of the last snapshot, as a backup program would.
    pub fn restore_as_copy(&self) {
        let store = self.folder.path().join("store");
        fs::remove_dir_all(&store).unwrap();
        copy_folder(&self.folder.path().join("snapshot"), &store);
    }

    pub fn downloads(&self) -> usize {
        let requests = self.server.requests();
        let package = |head: &&String| head.starts_with(&format!("GET {PACKAGE} "));
        requests.iter().filter(package).count()
    }
}

pub fn package_of(name: &str, contents: &str) -> Vec<u8> {
    package_of_files(&[(name, contents)])
}

pub fn package_of_files(files: &[(&str, &str)]) -> Vec<u8> {
    let mut archive = tar::Builder::new(Vec::new());
    for (name, contents) in files {
        let mut header = tar::Header::new_ustar();
        header.set_mode(0o755);
        header.set_size(contents.len().try_into().unwrap());
        archive
            .append_data(&mut header, name, contents.as_bytes())
            .unwrap();
    }
    compress(&archive.into_inner().unwrap())
}

pub fn package_with(platform: Platform, contents: &str) -> Vec<u8> {
    package_of(platform.main_binary(), contents)
}

/// Makes the store the owner of a copied build folder.
fn stamp_again(folder: &Path) {
    let path = folder.join(JOURNAL);
    let journal = fs::read_to_string(&path).unwrap();
    let metadata = |path: &Path| fs::symlink_metadata(folder.join(path)).unwrap();
    let mut stamped = String::new();
    for line in journal.lines() {
        let mut line = serde_json::from_str(line).unwrap();
        match &mut line {
            Line::Header { stamp, .. } => *stamp = FolderStamp::of(&metadata(Path::new(""))),
            Line::Folder { path, stamp } if stamp.is_some() => {
                *stamp = Some(FolderStamp::of(&metadata(path)));
            }
            Line::Finished { path, stamp } if folder.join(&*path).exists() => {
                *stamp = FileStamp::of(&metadata(path));
            }
            _ => {}
        }
        stamped += &(serde_json::to_string(&line).unwrap() + "\n");
    }
    fs::write(path, stamped).unwrap();
}

pub fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_folder(&path, &target);
        } else {
            fs::copy(path, target).unwrap();
        }
    }
}
