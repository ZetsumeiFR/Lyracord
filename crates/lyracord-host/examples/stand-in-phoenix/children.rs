//! The ways in which a client starts other programs.

use std::io::Write;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use crate::say;

/// Starts another program in one of the ways that a client can, and says how it was loaded.
pub fn children(way: &str) {
    start(
        way,
        "echo child preload=[$LD_PRELOAD] threads=$(ls /proc/$$/task | wc -l)",
    );
}

/// As above, and says which desktop session that program belongs to.
pub fn sessions(way: &str) {
    let script =
        "echo bus=[${DBUS_SESSION_BUS_ADDRESS-unset}] path=[$PATH] own=[${LYRACORD_BUS-unset}]";
    start(way, script);
}

/// Opens something with a program that it looks for by name, as a client opens a link.
pub fn open(opener: &str) {
    let (name, arguments) = opener.split_once(' ').unwrap_or((opener, ""));
    match Command::new(name)
        .args(arguments.split_whitespace())
        .output()
    {
        Ok(output) => {
            let printed = String::from_utf8(output.stdout).unwrap();
            say(&format!(
                "opened {:?} {}",
                output.status.code(),
                printed.trim_end()
            ));
        }
        Err(error) => say(&format!("not opened: {:?}", error.kind())),
    }
}

fn start(way: &str, script: &str) {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", script]);
    if way.ends_with("-changed") {
        command.env("ANOTHER", "1");
    }
    match way {
        "spawn" | "spawn-changed" => {}
        // With something to do before the program starts, the standard library forks.
        // SAFETY: it does nothing.
        "fork" | "fork-changed" => drop(unsafe { command.pre_exec(|| Ok(())) }),
        "posix-spawn" => return posix_spawn(script),
        "missing" => {
            for is_fork in [false, true] {
                let mut command = Command::new("/nonexistent");
                if is_fork {
                    // SAFETY: as above.
                    unsafe { command.pre_exec(|| Ok(())) };
                }
                assert!(command.spawn().is_err());
            }
            let error = Command::new("/nonexistent").exec();
            assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
            return say("missing");
        }
        "package" => {
            let program = std::env::current_exe().unwrap();
            let helper = program.parent().unwrap().join("../lib/helper");
            let mut helper = Command::new(helper.canonicalize().unwrap())
                // Under another name for itself, so that only the file tells what it is.
                .arg0("helper")
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            helper
                .stdin
                .take()
                .unwrap()
                .write_all(b"preload\n")
                .unwrap();
            assert!(helper.wait().unwrap().success());
            return;
        }
        other => panic!("unknown way {other}"),
    }
    let output = command.output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap().trim_end().to_owned();
    let (printed, errors) = (text(output.stdout), text(output.stderr));
    say(&format!("{printed} errors=[{errors}]"));
}

/// As the client's media library does it. The child prints the answer itself.
fn posix_spawn(script: &str) {
    unsafe extern "C" {
        static environ: *const *mut libc::c_char;
    }
    let script = std::ffi::CString::new(format!("{script} 'errors=[]'")).unwrap();
    let arguments = [
        c"sh".as_ptr(),
        c"-c".as_ptr(),
        script.as_ptr(),
        std::ptr::null(),
    ];
    let mut child = 0;
    // SAFETY: every text and list ends with a zero and lives longer than the call.
    unsafe {
        let failed = libc::posix_spawn(
            &raw mut child,
            c"/bin/sh".as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            arguments.as_ptr().cast(),
            environ,
        );
        assert_eq!(failed, 0);
        libc::waitpid(child, std::ptr::null_mut(), 0);
    }
}

/// Calls the functions in ways that the standard library does not, and says what came back.
pub fn raw() {
    let yes = [
        c"sh".as_ptr(),
        c"-c".as_ptr(),
        c"[ -z \"$LD_PRELOAD\" ]".as_ptr(),
        std::ptr::null(),
    ];
    let none = std::ptr::null();
    let mut child = 0;
    // SAFETY: as in `posix_spawn`. The attributes are set up before their use.
    unsafe {
        unsafe extern "C" {
            static environ: *const *mut libc::c_char;
        }
        let list = yes.as_ptr().cast();
        let by_path = libc::posix_spawn(
            &raw mut child,
            c"sh".as_ptr(),
            none,
            none.cast(),
            list,
            environ,
        );
        let mut status = -1;
        let searched = libc::posix_spawnp(
            &raw mut child,
            c"sh".as_ptr(),
            none,
            none.cast(),
            list,
            environ,
        );
        libc::waitpid(child, &raw mut status, 0);
        say(&format!("raw names {by_path} {searched} {status}"));

        let mut attributes: libc::posix_spawnattr_t = std::mem::zeroed();
        libc::posix_spawnattr_init(&raw mut attributes);
        libc::posix_spawnattr_setflags(&raw mut attributes, libc::POSIX_SPAWN_SETPGROUP as i16);
        for function in [libc::posix_spawn, libc::posix_spawnp] {
            function(
                &raw mut child,
                c"/bin/sh".as_ptr(),
                none,
                &raw const attributes,
                list,
                environ,
            );
            let has_own = libc::getpgid(child) == child;
            libc::waitpid(child, &raw mut status, 0);
            say(&format!("raw own group {has_own} {status}"));
        }

        let failed = libc::posix_spawn(
            &raw mut child,
            c"/bin/sh".as_ptr(),
            none,
            none.cast(),
            list,
            none.cast(),
        );
        libc::waitpid(child, &raw mut status, 0);
        say(&format!("raw no environment {failed} {status}"));

        let answer = libc::execvp(c"/nonexistent".as_ptr(), yes.as_ptr());
        let error = std::io::Error::last_os_error().raw_os_error();
        say(&format!("raw execvp {answer} {error:?}"));
    }
}
