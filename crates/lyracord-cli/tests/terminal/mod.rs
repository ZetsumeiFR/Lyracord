//! Runs a program in a terminal of its own, as a person does.
// Not every test file uses every helper.
#![allow(dead_code)]

use std::fs::File;
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rustix::fs::{Mode, OFlags, open};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{LocalModes, OptionalActions, Winsize, tcgetattr, tcsetattr, tcsetwinsize};

/// Far longer than a program is silent here, also one that compiles.
const PATIENCE: Duration = Duration::from_secs(600);

pub struct Terminal {
    keyboard: File,
    program: Child,
    output: Receiver<Vec<u8>>,
    errors: JoinHandle<String>,
    shown: Vec<u8>,
}

impl Terminal {
    /// Input and output are the terminal; errors go to a pipe, to tell them apart.
    pub fn start(mut command: Command, columns: u16) -> Self {
        let terminal = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&terminal).unwrap();
        unlockpt(&terminal).unwrap();
        let name = ptsname(&terminal, Vec::new()).unwrap();
        let inside = open(name, OFlags::RDWR | OFlags::NOCTTY, Mode::empty()).unwrap();
        let size = Winsize {
            ws_row: 24,
            ws_col: columns,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        tcsetwinsize(&inside, size).unwrap();
        // What is typed is not shown, so the screen holds only what the program printed.
        let mut modes = tcgetattr(&inside).unwrap();
        modes.local_modes.remove(LocalModes::ECHO);
        tcsetattr(&inside, OptionalActions::Now, &modes).unwrap();
        command
            .stdin(Stdio::from(inside.try_clone().unwrap()))
            .stdout(Stdio::from(inside))
            .stderr(Stdio::piped());
        let mut program = command.spawn().unwrap();
        // It holds the terminal open, which would then never end.
        drop(command);
        let keyboard = File::from(terminal);
        let mut screen = keyboard.try_clone().unwrap();
        let (send, output) = channel();
        thread::spawn(move || {
            let mut part = [0; 4096];
            // The end is an error on Linux.
            while let Ok(length @ 1..) = screen.read(&mut part) {
                if send.send(part[..length].to_vec()).is_err() {
                    break;
                }
            }
        });
        let mut errors = program.stderr.take().unwrap();
        Self {
            keyboard,
            program,
            output,
            errors: thread::spawn(move || {
                let mut text = String::new();
                errors.read_to_string(&mut text).unwrap();
                text
            }),
            shown: Vec::new(),
        }
    }

    pub fn type_in(&mut self, text: &str) {
        self.keyboard.write_all(text.as_bytes()).unwrap();
    }

    pub fn wait_for(&mut self, text: &str) {
        while !String::from_utf8_lossy(&self.shown).contains(text) {
            let more = self.output.recv_timeout(PATIENCE);
            self.shown
                .extend(more.unwrap_or_else(|_| panic!("the program did not show {text:?}")));
        }
    }

    /// Whether it succeeded, what it printed and its errors.
    pub fn end(mut self) -> (bool, String, String) {
        while let Ok(more) = self.output.recv_timeout(PATIENCE) {
            self.shown.extend(more);
        }
        let succeeded = self.program.wait().unwrap().success();
        let shown = String::from_utf8(self.shown).unwrap().replace("\r\n", "\n");
        (succeeded, shown, self.errors.join().unwrap())
    }
}
