//! Real processes on one cache folder. The other processes are this test binary, started again on
//! `helper`; both sides wait for each other's lines, never for a delay.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use lyracord_api::SiteId;
use lyracord_image::Image;
use lyracord_locate::{Cache, Locator, Resolution, Search, resolve};

use crate::locate_sends;
use crate::support::{Fixture, fixtures};

const FOLDER: &str = "LYRACORD_TEST_FOLDER";
/// How often to save, or nothing for as long as the process lives.
const SAVES: &str = "LYRACORD_TEST_SAVES";
const LOCATORS: [Locator; 1] = [Locator::new(SiteId::MessageSend, 1, locate_sends)];

fn fixture() -> (&'static Fixture, Image) {
    let (_, fixture) = &fixtures()[0];
    (fixture, fixture.image())
}

struct Helper {
    process: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Helper {
    fn start(folder: &Path, saves: &str) -> Self {
        let mut process = Command::new(std::env::current_exe().expect("this test binary"))
            .args(["--exact", "processes::helper"])
            .args(["--ignored", "--nocapture"])
            .env(FOLDER, folder)
            .env(SAVES, saves)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("a second process");
        let input = process.stdin.take().expect("a pipe");
        let output = BufReader::new(process.stdout.take().expect("a pipe"));
        let mut helper = Self {
            process,
            input,
            output,
        };
        helper.wait_for("READY");
        helper
    }

    fn wait_for(&mut self, end: &str) {
        let mut line = String::new();
        while !line.trim_end().ends_with(end) {
            line.clear();
            let read = self.output.read_line(&mut line).expect("the output");
            assert_ne!(read, 0, "the helper ended before {end}");
        }
    }

    fn go(&mut self) {
        writeln!(self.input, "go").expect("the helper listens");
    }
}

#[test]
#[ignore = "the second process of the other tests in this file, not a test"]
fn helper() {
    let folder = std::env::var_os(FOLDER).expect(FOLDER);
    let saves: usize = std::env::var(SAVES)
        .expect(SAVES)
        .parse()
        .unwrap_or(usize::MAX);
    let (_, image) = fixture();
    let cache = Cache::new(Path::new(&folder));
    let search = Search::new(&image);
    search.index();
    println!("READY");
    std::io::stdin().read_line(&mut String::new()).expect("go");
    for round in 0..saves {
        // Another version each time, so that every round searches and saves.
        let version = u32::try_from(round % 1000).unwrap() + 2;
        let locators = [Locator::new(SiteId::MessageSend, version, locate_sends)];
        let report = resolve(&search, &locators, Some(&cache));
        assert_eq!(report.sites[0].resolution(), &Resolution::Ready);
        assert!(report.cache_error.is_none(), "{:?}", report.cache_error);
        if round == 0 {
            println!("SAVED");
        }
    }
}

/// The one result file, which has to be whole at every moment.
fn assert_whole(folder: &Path) {
    let results: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect();
    assert_eq!(results.len(), 1, "{results:?}");
    let text = fs::read(&results[0]).unwrap();
    let parsed: Result<serde_json::Value, _> = serde_json::from_slice(&text);
    assert!(parsed.is_ok(), "{}", String::from_utf8_lossy(&text));
}

fn saves_and_reads_again(folder: &Path) {
    let (fixture, image) = fixture();
    let cache = Cache::new(folder);
    for _ in 0..2 {
        let report = resolve(&Search::new(&image), &LOCATORS, Some(&cache));
        let function = report.sites[0].places().function("send");
        assert_eq!(
            function.map(|function| function.start),
            Some(fixture.address("sends"))
        );
        assert!(report.cache_error.is_none(), "{:?}", report.cache_error);
    }
    assert_whole(folder);
}

#[test]
fn processes_that_save_at_once_leave_a_whole_file() {
    let folder = tempfile::tempdir().unwrap();
    // A process that finds the lock taken saves nothing, so its first line promises no file.
    saves_and_reads_again(folder.path());
    let mut helpers = [(); 3].map(|()| Helper::start(folder.path(), "200"));
    helpers.iter_mut().for_each(Helper::go);
    while helpers
        .iter_mut()
        .any(|helper| helper.process.try_wait().expect("a status").is_none())
    {
        assert_whole(folder.path());
    }
    for mut helper in helpers {
        assert!(helper.process.wait().unwrap().success());
    }
    saves_and_reads_again(folder.path());
}

/// Where in a save the kill lands is up to chance; that no place leaves damage is not.
#[test]
fn a_killed_save_leaves_a_whole_file_and_no_lock() {
    let folder = tempfile::tempdir().unwrap();
    for _ in 0..10 {
        let mut helper = Helper::start(folder.path(), "endless");
        helper.go();
        helper.wait_for("SAVED");
        helper.process.kill().unwrap();
        helper.process.wait().unwrap();
        assert_whole(folder.path());
        saves_and_reads_again(folder.path());
    }
}
