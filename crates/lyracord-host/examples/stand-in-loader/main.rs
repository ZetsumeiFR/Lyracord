//! The library for `tests/stand_in`: the real start of Lyracord, with sites for the stand-in client and
//! with switches in the environment.
//!
//! - It prints `reached <point>` at each point.
//! - `STAND_IN_STOP=<point>=abort` ends the process there, `=hold` waits there for a kill, `=doze`
//!   does so with many short sleeps, and `=panic` panics there.
//! - `STAND_IN_HEALTHY_MS` replaces the thirty seconds, and `STAND_IN_VERSION` the version.
//! - `STAND_IN_ENDLESS` never finishes loading, in any program.
//! - `STAND_IN_SELF_TEST` runs the self-test of `runtime`, `=waiting` leaves work waiting after it, and `STAND_IN_MISSING=<name>,...` leaves out
//!   what sites share.
//! - `STAND_IN_BUSY` keeps the engine busy after the first settings, until Lyracord has noticed it.
//! - `STAND_IN_THREAD` starts another thread first, `STAND_IN_NO_CHILDREN` ignores their end, and
//!   `STAND_IN_PLUGIN=hang|store` adds a plugin.

#![allow(unsafe_code)]

mod plugin;

use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use lyracord_api::{Plugin, SiteId};
use lyracord_core::settings::Settings;
use lyracord_hook::Hook;
use lyracord_host::{HostSite, Located, Options, Point, Probe, Refusal, Step};
use lyracord_image::{Address, Function as Found};
use lyracord_locate::{Locator, Places, Search, SharedId, Subject, Unresolved, exactly_one};

use plugin::Extra;

type Function = extern "C" fn(u64) -> u64;

static LOCATORS: [Locator; 8] = [
    Locator::new(SiteId::MessageSend, 1, |search| {
        exactly_one(
            "a text nobody wrote",
            search.image().find("stand-in: absent"),
        )?;
        Ok(Places::default())
    }),
    Locator::new(SiteId::UploadName, 1, |search| {
        exactly_one(
            "the common text",
            search.image().find("stand-in: the text of"),
        )?;
        Ok(Places::default())
    }),
    Locator::new(SiteId::Typing, 1, |search| {
        user(search, "stand-in: the text of typing")
    }),
    Locator::new(SiteId::Telemetry, 1, |search| {
        user(search, "stand-in: the text of the reports")
    }),
    Locator::new(SiteId::Ui, 1, |search| {
        user(search, "stand-in: the text of the pages")
    }),
    Locator::new(SiteId::Palette, 1, |search| {
        user(search, "stand-in: the text of the colors")
    }),
    Locator::new(SiteId::ImageViewer, 1, |_| {
        Err(Unresolved::incompatible("made up"))
    }),
    Locator::not_implemented(SiteId::CodeBlock),
];

static SHARED: [Locator<SharedId>; 3] = [
    Locator::new(SharedId::Allocator, 1, |search| {
        Ok(Places::default()
            .call("allocate", using(search, "stand-in: how memory is made")?)
            .call("release", using(search, "stand-in: how memory is freed")?))
    }),
    Locator::new(SharedId::InterfaceThread, 1, |search| {
        let methods = text(search, "stand-in: the dispatcher methods")?;
        Ok(Places::default()
            .hook(
                "hand-over",
                using(search, "stand-in: who gets the dispatcher")?,
            )
            .call("post", using(search, "stand-in: how work is given")?)
            .data("methods", methods))
    }),
    Locator::new(SharedId::Frame, 1, |search| {
        Ok(Places::default()
            .hook(
                "queue-effect",
                using(search, "stand-in: how a change is queued")?,
            )
            .call(
                "refresh-windows",
                using(search, "stand-in: how all is drawn anew")?,
            ))
    }),
];

fn text(search: &Search<'_>, text: &str) -> Result<Address, Unresolved> {
    exactly_one("text", search.image().find(text))
}

/// The function that uses a text.
fn using(search: &Search<'_>, wanted: &str) -> Result<Found, Unresolved> {
    let users = search.index().references_to(text(search, wanted)?);
    let users = users
        .iter()
        .filter_map(|user| search.image().function_at(user.source));
    exactly_one("function", users)
}

fn user(search: &Search<'_>, text: &str) -> Result<Places, Unresolved> {
    Ok(Places::default().hook("function", using(search, text)?))
}

static MESSAGE_SEND: HostSite = HostSite::inactive(SiteId::MessageSend);
static UPLOAD_NAME: HostSite = HostSite::inactive(SiteId::UploadName);
static PALETTE: HostSite = HostSite::inactive(SiteId::Palette);
static IMAGE_VIEWER: HostSite = HostSite::inactive(SiteId::ImageViewer);
static CODE_BLOCK: HostSite = HostSite::inactive(SiteId::CodeBlock);
static SITES: [&HostSite; 8] = [
    &MESSAGE_SEND,
    &UPLOAD_NAME,
    &TYPING,
    &TELEMETRY,
    &UI,
    &PALETTE,
    &IMAGE_VIEWER,
    &CODE_BLOCK,
];

static TYPING: HostSite = HostSite::new(SiteId::Typing, |located| {
    install(located, typing, &TYPING_HOOK)
});
static TYPING_HOOK: OnceLock<Hook<Function>> = OnceLock::new();

extern "C" fn typing(number: u64) -> u64 {
    let hook = TYPING_HOOK.get().expect("installed");
    TYPING.gate().pass(
        number,
        |number| {
            assert_ne!(number, 13, "the words of a private message");
            Step::Continue(number + 1)
        },
        |number| (hook.original())(number),
    )
}

static UI: HostSite = HostSite::new(SiteId::Ui, |located| install(located, ui, &UI_HOOK));
static UI_HOOK: OnceLock<Hook<Function>> = OnceLock::new();

extern "C" fn ui(number: u64) -> u64 {
    let hook = UI_HOOK.get().expect("installed");
    UI.gate().pass(
        number,
        |number| {
            if number == 0 {
                Step::Answer(7)
            } else {
                Step::Continue(number)
            }
        },
        |number| (hook.original())(number),
    )
}

static TELEMETRY: HostSite = HostSite::new(SiteId::Telemetry, |located| {
    install(located, ui, &TELEMETRY_HOOK)
});
static TELEMETRY_HOOK: OnceLock<Hook<Function>> = OnceLock::new();

fn install(
    located: &Located,
    detour: Function,
    hook: &OnceLock<Hook<Function>>,
) -> Result<(), Refusal> {
    // SAFETY: every function of the stand-in client that a locator above returns takes and returns one
    // number.
    let installed = unsafe { located.hook("function", detour) }?;
    hook.set(installed).map_err(|_| Refusal::Twice)
}

struct Switches;

fn switch(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn stop() -> Option<&'static (String, String)> {
    static STOP: OnceLock<Option<(String, String)>> = OnceLock::new();
    STOP.get_or_init(|| {
        let value = switch("STAND_IN_STOP")?;
        let (point, action) = value.split_once('=')?;
        Some((point.to_owned(), action.to_owned()))
    })
    .as_ref()
}

impl Probe for Switches {
    fn reach(&self, point: Point) {
        let name = match point {
            Point::Installing(site) => format!("installing {site}"),
            Point::FirstCall(site) => format!("first-call {site}"),
            point => format!("{point:?}").to_lowercase(),
        };
        let line = format!("reached {name}\n");
        // One write, so that lines of two threads do not mix.
        // SAFETY: the buffer is valid for its length.
        unsafe { libc::write(1, line.as_ptr().cast(), line.len()) };
        static BUSY: Mutex<Option<Sender<()>>> = Mutex::new(None);
        let mut busy = BUSY.lock().expect("no panic under it");
        match point {
            Point::Applied if busy.is_none() && is_set(&KEEPS_BUSY, "STAND_IN_BUSY") => {
                *busy = Some(keep_engine_busy());
            }
            Point::Busy => {
                let release = busy.as_ref().expect("nothing else keeps it busy");
                release.send(()).expect("the engine is still busy");
            }
            _ => {}
        }
        drop(busy);
        match stop() {
            Some((point, action)) if *point == name => match action.as_str() {
                "abort" => {
                    // The system's crash collector has nothing to learn here.
                    // SAFETY: changes only a flag of this process.
                    #[cfg(target_os = "linux")]
                    unsafe {
                        libc::prctl(libc::PR_SET_DUMPABLE, 0)
                    };
                    std::process::abort();
                }
                "panic" => panic!("the words of a private message"),
                // As a loop that tries something again and again: the thread sleeps and wakes up.
                "doze" => loop {
                    std::thread::sleep(Duration::from_millis(1));
                },
                _ => loop {
                    // SAFETY: waits for a signal.
                    unsafe { libc::pause() };
                },
            },
            _ => {}
        }
    }

    fn is_shared_missing(&self, shared: SharedId) -> bool {
        switch("STAND_IN_MISSING")
            .is_some_and(|names| names.split(',').any(|name| name == shared.name()))
    }

    fn tests_runtime(&self) -> bool {
        static IS_ASKED: OnceLock<bool> = OnceLock::new();
        self.keeps_work_waiting() || is_set(&IS_ASKED, "STAND_IN_SELF_TEST")
    }

    fn keeps_work_waiting(&self) -> bool {
        static IS_ASKED: OnceLock<bool> = OnceLock::new();
        *IS_ASKED.get_or_init(|| switch("STAND_IN_SELF_TEST").is_some_and(|how| how == "waiting"))
    }

    fn plugins(&self) -> Vec<Box<dyn Plugin>> {
        static KIND: OnceLock<Option<String>> = OnceLock::new();
        KIND.get_or_init(|| switch("STAND_IN_PLUGIN"))
            .iter()
            .map(|kind| Box::new(Extra::new(kind)) as Box<dyn Plugin>)
            .collect()
    }

    fn is_test(&self) -> bool {
        true
    }
}

/// Read in the constructor, before another thread exists.
static KEEPS_BUSY: OnceLock<bool> = OnceLock::new();

fn is_set(known: &OnceLock<bool>, name: &str) -> bool {
    *known.get_or_init(|| switch(name).is_some())
}

/// Reads settings that do not come, and returns once that has begun. A message ends it.
fn keep_engine_busy() -> Sender<()> {
    let (release, released) = channel::<()>();
    let (begin, begun) = channel();
    std::thread::spawn(move || {
        let engine = lyracord_host::engine().expect("the settings were applied");
        let gave_up = engine.update_settings(|| {
            begin.send(()).expect("somebody waits");
            released.recv().expect("a message");
            Err::<Settings, _>(())
        });
        assert!(gave_up.is_err());
    });
    begun.recv().expect("the engine is free");
    release
}

extern "C" fn start() {
    static OPTIONS: OnceLock<Options> = OnceLock::new();
    if switch("STAND_IN_ENDLESS").is_some() {
        loop {
            std::thread::park();
        }
    }
    is_set(&KEEPS_BUSY, "STAND_IN_BUSY");
    if switch("STAND_IN_THREAD").is_some() {
        std::thread::spawn(std::thread::park);
    }
    if switch("STAND_IN_NO_CHILDREN").is_some() {
        // SAFETY: before any other code of the program.
        unsafe { libc::signal(libc::SIGCHLD, libc::SIG_IGN) };
    }
    let options = OPTIONS.get_or_init(|| Options {
        version: switch("STAND_IN_VERSION").map_or(env!("CARGO_PKG_VERSION"), |text| text.leak()),
        locators: &LOCATORS,
        shared: &SHARED,
        sites: &SITES,
        healthy_after: switch("STAND_IN_HEALTHY_MS").map_or(Duration::MAX, |time| {
            Duration::from_millis(time.parse().expect("a number"))
        }),
        tick: Duration::from_millis(20),
        probe: &Switches,
    });
    lyracord_host::enter(options);
}

lyracord_host::replace_system_functions!();

#[used]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static START: extern "C" fn() = start;
