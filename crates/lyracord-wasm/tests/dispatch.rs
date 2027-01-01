mod guests;
use lyracord_api::{ChannelId, MessageKind, Typing, UploadName};
use lyracord_core::engine::{Outcome, PluginState};
use std::time::Instant;

#[test]
fn delivers_messages_edits_upload_and_typing() {
    eprintln!("TRACE_BEGIN_PULLEY");
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("plugins");
    guests::write(
        &dir,
        "first",
        ("@ENABLE@", "i32.const 64 i32.const 6 call $log"),
    );
    let (engine, _) = guests::start(tmp.path(), guests::load(&guests::sandbox(), &dir));
    assert_eq!(engine.plugins()[0].state, PluginState::Enabled);
    for kind in [MessageKind::New, MessageKind::Edit] {
        let mut event = guests::event();
        event.kind = kind;
        let mut expected = event.clone();
        expected.text = "edited".into();
        assert_eq!(engine.deliver(event), Outcome::Continue(expected));
    }
    assert_eq!(
        engine.deliver(UploadName {
            name: "fixture".into()
        }),
        Outcome::Blocked
    );
    assert_eq!(
        engine.deliver(Typing {
            channel: ChannelId(1)
        }),
        Outcome::Blocked
    );
    eprintln!("TRACE_END_PULLEY");
}

/// Address and size of everything that is executable here, system libraries included. What only
/// may become so does not count: on macOS that is every ordinary allocation. A process may always look at itself, so this asks nobody for a permission.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn executable_memory() -> Vec<(u64, u64)> {
    const PROC_PIDREGIONINFO: i32 = 7;
    let size = size_of::<libc::proc_regioninfo>() as i32;
    let mut found = Vec::new();
    let mut at = 0;
    loop {
        let mut region = std::mem::MaybeUninit::<libc::proc_regioninfo>::zeroed();
        // SAFETY: fills exactly one record, and all its fields are integers.
        let region = unsafe {
            let pid = std::process::id() as i32;
            let written = region.as_mut_ptr().cast();
            if libc::proc_pidinfo(pid, PROC_PIDREGIONINFO, at, written, size) != size {
                return found;
            }
            region.assume_init()
        };
        if region.pri_protection & libc::PROT_EXEC as u32 != 0 {
            found.push((region.pri_address, region.pri_size));
        }
        at = region.pri_address + region.pri_size;
    }
}

/// In a process of its own, because other tests load code meanwhile.
#[cfg(target_os = "macos")]
#[test]
fn compiling_instantiating_and_executing_need_no_executable_memory() {
    const KEY: &str = "LYRACORD_TEST_EXECUTABLE_MEMORY";
    const NAME: &str = "compiling_instantiating_and_executing_need_no_executable_memory";
    if std::env::var_os(KEY).is_none() {
        let own = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME, "--nocapture"])
            .env(KEY, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&own.stderr);
        assert!(own.status.success(), "{said}");
        return;
    }
    // The first round loads what the system loads only when it is needed.
    delivers_messages_edits_upload_and_typing();
    let before = executable_memory();
    assert!(!before.is_empty(), "the program itself is executable");
    delivers_messages_edits_upload_and_typing();
    assert_eq!(executable_memory(), before);
}

#[cfg(target_os = "linux")]
#[test]
fn compiling_instantiating_and_executing_never_map_executable_pages() {
    let tmp = tempfile::tempdir().unwrap();
    let trace = tmp.path().join("trace");
    if std::process::Command::new("strace")
        .arg("-V")
        .output()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        use std::io::Write;
        writeln!(
            std::io::stderr().lock(),
            "SKIPPED executable-map syscall trace: strace not installed"
        )
        .unwrap();
        return;
    }
    let status = std::process::Command::new("strace")
        .args([
            "-f",
            "-qq",
            "-e",
            "trace=execve,mmap,mprotect,pkey_mprotect,write,writev",
            "-o",
        ])
        .arg(&trace)
        .arg(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "delivers_messages_edits_upload_and_typing",
            "--nocapture",
        ])
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "{}",
        String::from_utf8_lossy(&status.stderr)
    );
    let trace = std::fs::read_to_string(trace).unwrap();
    let (_, trace) = trace.split_once("TRACE_BEGIN_PULLEY").unwrap();
    let (active, _) = trace.split_once("TRACE_END_PULLEY").unwrap();
    let mut helpers = std::collections::BTreeSet::new();
    let mut pending = std::collections::BTreeSet::new();
    let mut client_mmap = false;
    for line in active.lines() {
        let Some(pid) = line
            .split_whitespace()
            .next()
            .and_then(|p| p.parse::<u32>().ok())
        else {
            continue;
        };
        if line.contains("execve(\"/proc/self/fd/") {
            pending.insert(pid);
        }
        if pending.contains(&pid)
            && (line.contains("execve(") || line.contains("execve resumed>"))
            && line.trim_end().ends_with("= 0")
        {
            pending.remove(&pid);
            helpers.insert(pid);
        }
        if !helpers.contains(&pid) {
            client_mmap |= line.contains("mmap(");
            assert!(
                !line.contains("PROT_EXEC"),
                "unexpected executable mapping in client: {line}"
            );
        }
    }
    assert!(
        !helpers.is_empty(),
        "trace did not observe a successful compiler exec"
    );
    assert!(client_mmap, "trace missing client memory activity");
}

#[test]
fn a_hung_plugin_preserves_the_previous_edit_and_restarts_fresh() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("plugins");
    guests::write(&dir, "first", ("@ENABLE@", ""));
    guests::write(
        &dir,
        "second",
        (
            "@MESSAGE@",
            "(loop $forever i32.const 64 i32.const 6 call $log br $forever)",
        ),
    );
    let (engine, store) = guests::start(tmp.path(), guests::load(&guests::sandbox(), &dir));
    let start = Instant::now();
    let mut expected = guests::event();
    expected.text = "edited".into();
    assert_eq!(engine.deliver(guests::event()), Outcome::Continue(expected));
    let elapsed = start.elapsed();
    assert!(elapsed.as_millis() < 100, "{elapsed:?}");
    let info = engine.plugins();
    assert!(matches!(info[1].state, PluginState::Faulted { .. }));
    for wanted in [false, true] {
        engine
            .update_settings(|| {
                store
                    .update(|e| {
                        e.set_wanted(&info[1].manifest.id, wanted);
                        Ok(())
                    })
                    .map(|l| l.settings)
            })
            .unwrap();
    }
    assert_eq!(engine.plugins()[1].state, PluginState::Enabled);
    println!("previous edit retained, loop faulted in {elapsed:?}, fresh enable succeeded");
}
