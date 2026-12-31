//! Two real processes on one settings file. The second process is this test binary, started
//! again on `helper`; both sides wait for each other's lines, never for a delay.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use super::*;

const FOLDER: &str = "LYRACORD_TEST_FOLDER";
const ROLE: &str = "LYRACORD_TEST_ROLE";
const SAVES: i64 = 25;
/// Only a circuit breaker: a writer that never gets its turn fails instead of hanging.
const PATIENT: Duration = Duration::from_secs(60);

struct Helper {
    process: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Helper {
    fn start(folder: &Path, role: &str) -> Self {
        let mut process = Command::new(std::env::current_exe().expect("this test binary"))
            .args(["--exact", "settings::tests::processes::helper"])
            .args(["--ignored", "--nocapture"])
            .env(FOLDER, folder)
            .env(ROLE, role)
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
        helper.wait_until_ready();
        helper
    }

    fn wait_until_ready(&mut self) {
        let mut line = String::new();
        while !line.trim_end().ends_with("READY") {
            line.clear();
            let read = self
                .output
                .read_line(&mut line)
                .expect("the helper's output");
            assert_ne!(read, 0, "the helper ended before it was ready");
        }
    }

    fn go(&mut self) {
        writeln!(self.input, "go").expect("the helper listens");
    }

    fn finish(mut self) {
        std::io::copy(&mut self.output, &mut std::io::sink()).expect("the helper's output");
        assert!(self.process.wait().expect("an exit status").success());
    }
}

fn ready_then_wait() {
    println!("READY");
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .expect("the parent's line");
    assert_eq!(line, "go\n");
}

fn add_one(settings: &mut SettingsEdit<'_>) -> Result<(), SettingError> {
    let next = speed_of(settings) + 1;
    settings.set_value(&manifest(), &speed(), SettingValue::Integer(next))
}

#[test]
#[ignore = "the second process of the other tests in this file, not a test"]
fn helper() {
    let mut store = SettingsStore::new(std::env::var_os(FOLDER).expect(FOLDER));
    store.lock_wait = PATIENT;
    match std::env::var(ROLE).expect(ROLE).as_str() {
        "count" => {
            ready_then_wait();
            for _ in 0..SAVES {
                store.update(add_one).expect("a save");
            }
        }
        "hold" => {
            store
                .update(|settings| {
                    ready_then_wait();
                    settings.set_wanted(&plugin(), true);
                    Ok(())
                })
                .expect("a save");
        }
        "theme" => {
            ready_then_wait();
            store
                .update(|settings| {
                    assert_eq!(settings.granted(&plugin()), [].into());
                    settings.set_active_theme(Some("dusk".to_owned()));
                    Ok(())
                })
                .expect("a save");
        }
        other => panic!("unknown role {other}"),
    }
}

#[test]
fn two_writing_processes_lose_no_update() {
    let (folder, store) = two_saves();
    let mut helpers = ["count", "count"].map(|role| Helper::start(folder.path(), role));
    helpers.iter_mut().for_each(Helper::go);
    helpers.into_iter().for_each(Helper::finish);
    let loaded = store.load().expect("the result");
    assert_eq!(speed_of(&loaded.settings), 2 + 2 * SAVES);
    assert_eq!(loaded.recovery, None);
}

#[test]
fn a_save_during_another_process_save_is_refused_then_builds_on_it() {
    let (folder, mut store) = two_saves();
    let mut holder = Helper::start(folder.path(), "hold");
    store.lock_wait = Duration::ZERO;
    let refused = set_speed(&store, 9);
    assert!(
        matches!(refused, Err(SettingsError::Busy { .. })),
        "{refused:?}"
    );

    holder.go();
    holder.finish();
    let saved = set_speed(&store, 9).expect("a free lock").settings;
    assert!(
        saved.is_wanted(&plugin()),
        "the other process's change was lost"
    );
}

#[test]
fn a_save_from_another_process_after_damage_restores_no_permission() {
    let (folder, store) = super::damage::revoked_after_a_grant();
    let mut other = Helper::start(folder.path(), "theme");
    put(folder.path(), "settings.json", "broken");
    other.go();
    other.finish();
    let after = store.load().expect("a repaired file");
    assert_eq!(after.recovery, None);
    assert_eq!(after.settings.active_theme(), Some("dusk"));
    assert_eq!(after.settings.granted(&plugin()), [].into());
}
