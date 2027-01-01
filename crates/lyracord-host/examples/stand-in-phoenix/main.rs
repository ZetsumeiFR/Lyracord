//! Plays the client in `tests/stand_in`. It does what it reads line by line, and prints the results.

#![allow(unsafe_code)]

mod children;
mod found;
#[cfg(target_arch = "x86_64")]
mod interface;

use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::process::Command;

fn say(text: &str) {
    let mut output = std::io::stdout().lock();
    writeln!(output, "{text}").unwrap();
    output.flush().unwrap();
}

/// The next line, read as an event loop does: the thread sleeps until something comes or time passes.
fn next_line(rest: &mut Vec<u8>) -> Option<String> {
    loop {
        if let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = rest.drain(..=end).collect();
            return Some(String::from_utf8_lossy(&line[..end]).into_owned());
        }
        let mut input = libc::pollfd {
            fd: 0,
            events: libc::POLLIN,
            revents: 0,
        };
        #[cfg(target_arch = "x86_64")]
        interface::turn();
        // SAFETY: one valid entry.
        if unsafe { libc::poll(&raw mut input, 1, 1) } == 1 {
            let mut buffer = [0; 256];
            let count = std::io::stdin().read(&mut buffer).unwrap();
            if count == 0 {
                return None;
            }
            rest.extend(&buffer[..count]);
        }
    }
}

/// Starts the program again in one of the ways that a client can.
fn restart(way: &str) {
    let program = std::env::current_exe().unwrap();
    match way {
        // A helper waits for the end of this process first.
        "helper" => {
            let script = "while kill -0 $0 2>/dev/null; do sleep 0.01; done; \"$1\"";
            Command::new("/bin/sh")
                .args(["-c", script, &std::process::id().to_string()])
                .arg(program)
                .process_group(0)
                .spawn()
                .unwrap();
            std::process::exit(0);
        }
        "in-place" => panic!("{}", Command::new(program).exec()),
        other => panic!("unknown way {other}"),
    }
}

fn main() {
    say("main");
    let mut rest = Vec::new();
    while let Some(line) = next_line(&mut rest) {
        let (command, argument) = line.split_once(' ').unwrap_or((&line, ""));
        let number = || argument.parse::<u64>().unwrap();
        match command {
            "typing" => say(&format!("typing {}", found::typing(number()))),
            "ui" => say(&format!("ui {}", found::ui(number()))),
            "palette" => say(&format!("palette {}", found::palette(number()))),
            "telemetry" => {
                found::telemetry(3);
                say("telemetry");
            }
            #[cfg(target_arch = "x86_64")]
            "dispatcher" => {
                interface::open();
                say("dispatcher");
            }
            #[cfg(target_arch = "x86_64")]
            "interface" => say(&interface::state()),
            "children" => children::children(argument),
            "sessions" => children::sessions(argument),
            "open" => children::open(argument),
            "bus" => say(&format!(
                "bus {}",
                std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or("unset".into())
            )),
            "raw" => children::raw(),
            "fork" => {
                let started = std::time::Instant::now();
                // SAFETY: the child does nothing but end.
                unsafe {
                    let child = libc::fork();
                    if child == 0 {
                        libc::_exit(0);
                    }
                    libc::waitpid(child, std::ptr::null_mut(), 0);
                }
                let is_quick = started.elapsed() < std::time::Duration::from_secs(1);
                say(if is_quick {
                    "forked and ended quickly"
                } else {
                    "forked and waited"
                });
            }
            "arguments" => {
                let arguments: Vec<_> = std::env::args().skip(1).collect();
                say(&format!("arguments {arguments:?}"));
            }
            "data" => say(&format!(
                "data {}",
                std::env::var("LIBDISCORD_DATA_DIR").unwrap_or_default()
            )),
            "preload" => say(&format!(
                "preload {}",
                std::env::var("LD_PRELOAD").unwrap_or_default()
            )),
            "restart" => restart(argument),
            // Such as a browser: it outlives the client.
            "background" => {
                let script = "sleep 30 >/dev/null 2>&1 &";
                Command::new("/bin/sh")
                    .args(["-c", script])
                    .status()
                    .unwrap();
                say("background");
            }
            "library" => {
                let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
                let is_loaded = ["stand_in_loader", "liblyracord"]
                    .iter()
                    .any(|name| maps.contains(name));
                say(&format!("library {is_loaded}"));
            }
            "crash" => {
                // Rust's own handler would let the program go on after a signal that is no fault.
                // SAFETY: the end of this process is what the test asked for.
                unsafe {
                    // The system's crash collector has nothing to learn here.
                    #[cfg(target_os = "linux")]
                    libc::prctl(libc::PR_SET_DUMPABLE, 0);
                    libc::signal(libc::SIGSEGV, libc::SIG_DFL);
                    libc::raise(libc::SIGSEGV);
                }
            }
            "exit" => std::process::exit(argument.parse().unwrap()),
            // SAFETY: as above.
            "exit-at-once" => unsafe { libc::_exit(argument.parse().unwrap()) },
            other => panic!("unknown command {other}"),
        }
    }
}
