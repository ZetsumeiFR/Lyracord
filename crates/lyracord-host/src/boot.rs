//! The start inside the library's constructor.

use std::ffi::{CStr, OsStr, c_void};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use lyracord_core::engine::Engine;
use lyracord_core::paths::Paths;
use lyracord_core::recovery::{ProcessLock, Reason, RecoveryFile, Stage, Versions};
use lyracord_locate::{Cache, Locator, SharedId};

#[cfg(target_os = "linux")]
use crate::children;
use crate::client::{self, Client};
use crate::contain::{contain, silence};
#[cfg(target_os = "macos")]
use crate::macos::{self, threads as count_threads};
use crate::plan::Plan;
use crate::probe::{NoProbe, Point, Probe};
use crate::service::{self, Shared};
use crate::{HostSite, ending, marker};

/// What a library is made of. The shipped one uses `Options::shipped`.
pub struct Options {
    /// Of Lyracord. The marker goes by it.
    pub version: &'static str,
    pub locators: &'static [Locator],
    pub shared: &'static [Locator<SharedId>],
    pub sites: &'static [&'static HostSite],
    /// How long the event loop has to run before a start counts as healthy.
    pub healthy_after: Duration,
    /// How often Lyracord looks at the settings file and writes `status.json`.
    pub tick: Duration,
    pub probe: &'static dyn Probe,
}

impl Options {
    pub const fn shipped(probe: &'static dyn Probe) -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION"),
            locators: &lyracord_locate::SITES,
            shared: &lyracord_locate::SHARED,
            sites: &crate::SITES,
            healthy_after: Duration::from_secs(30),
            tick: Duration::from_secs(2),
            probe,
        }
    }
}

/// Exported, so that it stays in the file, where the launcher looks for it.
#[unsafe(no_mangle)]
pub static LYRACORD_BUILD: &str = lyracord_build::MARK;

/// Everything about this start, for as long as the process lives.
pub(crate) struct Host {
    pub options: &'static Options,
    pub paths: Paths,
    pub client: Client,
    pub library: Option<PathBuf>,
    pub recovery: Option<Reason>,
    pub plan: Plan,
    /// How many threads there were when the hooks were installed.
    pub threads: Option<usize>,
    pub started: Instant,
    pub started_at: SystemTime,
    /// How long the client had to wait for Lyracord.
    pub load_time: OnceLock<Duration>,
    pub engine: OnceLock<Engine>,
    pub shared: Mutex<Shared>,
}

static HOST: OnceLock<Host> = OnceLock::new();
static OPTIONS: OnceLock<&'static Options> = OnceLock::new();

pub(crate) fn host() -> Option<&'static Host> {
    HOST.get()
}

pub(crate) fn probe() -> &'static dyn Probe {
    OPTIONS.get().map_or(&NoProbe, |options| options.probe)
}

/// The library's constructor. See the [crate documentation](crate) for its rules.
pub fn enter(options: &'static Options) {
    silence();
    #[cfg(target_os = "linux")]
    children::find_system_functions();
    if contain(|| start(options)).is_none() {
        // The client goes on. Without all of Lyracord it may never count as healthy.
        contain(leave);
    }
}

fn start(options: &'static Options) -> Option<()> {
    let started = Instant::now();
    let paths = Paths::from_env().ok()?;
    let client = client::managed(&paths)?;
    OPTIONS.set(options).ok()?;
    options.probe.reach(Point::Entered);

    let library = library();
    #[cfg(target_os = "linux")]
    if let Some(library) = &library {
        children::leave_out(library, &client.folder);
    }
    #[cfg(target_os = "macos")]
    macos::remember_main_thread();
    let threads = count_threads();
    let running = match ProcessLock::running(&paths.data) {
        // The client itself allows only one as well: this one hands over to the other and ends.
        Ok(None) => return None,
        Ok(Some(running)) => Ok(running),
        Err(error) => Err(error),
    };
    let versions = Versions {
        lyracord: options.version.to_owned(),
        ..Versions::new(&client.version, &client.package)
    };
    let verdict = running
        .and_then(|running| marker::begin(RecoveryFile::new(&paths.data), running, &versions));
    ending::register();
    options.probe.reach(Point::Marked);

    let recovery = verdict.as_ref().ok().and_then(|verdict| verdict.recovery);
    let plan = match &verdict {
        Err(error) => Err(format!(
            "the marker for the recovery cannot be written: {}",
            error.kind()
        )),
        Ok(verdict) => match (verdict.recovery, threads) {
            (Some(reason), _) => Err(format!("recovery: {reason}")),
            (None, Some(2..)) => Err("another thread already runs in the client".to_owned()),
            (None, _) => Ok(verdict),
        },
    };
    let plan = match plan {
        // SAFETY: this is the constructor, and the threads were counted.
        Ok(verdict) => unsafe {
            Plan::carry_out(options, &Cache::new(paths.site_cache()), verdict)
        },
        Err(reason) => Plan::without_hooks(options, &reason),
    };
    let host = HOST.get_or_init(|| Host {
        options,
        paths,
        client,
        library,
        recovery,
        plan,
        threads,
        started,
        started_at: SystemTime::now(),
        load_time: OnceLock::new(),
        engine: OnceLock::new(),
        shared: Mutex::default(),
    });
    service::start(host);
    options.probe.reach(Point::Started);
    leave();
    options.probe.reach(Point::Left);
    Some(())
}

/// The constructor is done. Only from here on the client can prove that it is healthy.
fn leave() {
    // If this fails, the marker says that the client is still loading. That counts the same.
    drop(marker::stage(Stage::Starting));
    if let Some(host) = HOST.get() {
        let _ = host.load_time.set(host.started.elapsed());
    }
}

/// The file this library was loaded from.
fn library() -> Option<PathBuf> {
    // SAFETY: an all-zero `Dl_info` is valid, and `dladdr` only fills it in for an address inside
    // this library.
    let info = unsafe {
        let mut info: libc::Dl_info = std::mem::zeroed();
        let own = (library as fn() -> Option<PathBuf>) as *const c_void;
        (libc::dladdr(own, &raw mut info) != 0 && !info.dli_fname.is_null()).then_some(info)?
    };
    // SAFETY: `dladdr` gives a string that lives as long as the library.
    let name = unsafe { CStr::from_ptr(info.dli_fname) };
    fs::canonicalize(OsStr::from_bytes(name.to_bytes())).ok()
}

/// `None` where the system does not say.
#[cfg(target_os = "linux")]
fn count_threads() -> Option<usize> {
    Some(fs::read_dir("/proc/self/task").ok()?.count())
}
