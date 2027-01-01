use std::collections::BTreeSet;
use std::fmt;

use super::Versions;
use super::versions::KNOWN_VERSIONS;
use lyracord_api::SiteId;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// In a row, without a named site.
const FAILED_STARTS: u32 = 2;
/// In a row, each of a client that was healthy.
const CRASHES: u32 = 3;

/// In their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stage {
    /// Inside the library's constructor, before the client's own code.
    Loading,
    /// In the client's own code.
    Starting,
    /// The event loop ran for a while.
    Healthy,
}

/// How a process ended, as the system tells its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum End {
    Exit(i32),
    Signal(i32),
}

/// Why the client starts without hooks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    FailedStarts,
    Crashes,
    Asked,
}

impl fmt::Display for Reason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::FailedStarts => {
                "Discord ended twice in a row before it had run well for 30 seconds: it crashed, was killed, \
                 or the session ended"
            }
            Self::Crashes => "Discord crashed three times in a row",
            Self::Asked => "you asked for it",
        })
    }
}

/// A site by its stable name. An unknown name makes the file unreadable, as any other damage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Site(SiteId);

impl Serialize for Site {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.as_str())
    }
}

impl<'de> Deserialize<'de> for Site {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        name.parse().map(Self).map_err(de::Error::custom)
    }
}

/// The marker of one client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pid: u32,
    /// Which start of the computer this was.
    boot: String,
    stage: Stage,
    /// The sites that are being installed or are in their first call.
    named: BTreeSet<Site>,
    /// The client started itself again, after an earlier run of the same launch.
    is_restart: bool,
    end: Option<End>,
}

/// What an end says about Lyracord.
enum Verdict {
    Clean,
    Nothing,
    FailedStart,
    Crash,
    Sites,
}

/// Whether someone asked the process to end, instead of a fault.
fn is_kill(signal: i32) -> bool {
    // SIGHUP, SIGINT, SIGQUIT, SIGKILL and SIGTERM have these numbers on Linux and macOS.
    matches!(signal, 1 | 2 | 3 | 9 | 15)
}

impl Run {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    pub fn end(&self) -> Option<End> {
        self.end
    }

    pub fn named(&self) -> impl Iterator<Item = SiteId> {
        self.named.iter().map(|site| site.0)
    }

    /// Whether somebody will still write down how this run ended, or is just doing it.
    fn is_open(&self, boot: &str) -> bool {
        self.end.is_none() && self.boot == boot
    }

    fn verdict(&self, boot: &str) -> Verdict {
        let was_killed = match self.end {
            Some(End::Exit(0)) => return Verdict::Clean,
            None if self.boot != boot => return Verdict::Nothing,
            None => true,
            Some(End::Signal(signal)) => is_kill(signal),
            // The client or a shell between may turn a signal into an exit code.
            Some(End::Exit(code)) => is_kill(code.saturating_sub(128)),
        };
        match self.stage {
            _ if !self.named.is_empty() => Verdict::Sites,
            Stage::Loading | Stage::Starting => Verdict::FailedStart,
            Stage::Healthy if was_killed => Verdict::Nothing,
            Stage::Healthy => Verdict::Crash,
        }
    }
}

/// See the [module](super) for the rules.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// Every version that was here, the one that was used last at the end.
    versions: Vec<Versions>,
    run: Option<Run>,
    sites_off: BTreeSet<Site>,
    failed_starts: u32,
    crashes: u32,
    recovery: Option<Reason>,
    /// Whether the client of the last launch has begun. `None` when no launcher was there.
    launch: Option<Launch>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Launch {
    Waiting,
    Begun,
}

impl State {
    /// What a file that cannot be read stands for.
    pub(super) fn damaged() -> Self {
        Self {
            failed_starts: 1,
            ..Self::default()
        }
    }

    /// Draws the conclusions from the last run and forgets it. Doing it again changes nothing. Only
    /// for whoever holds the [lock](super::ProcessLock::running): the run of a living client is not
    /// over. `boot` is the [`boot_id`](super::boot_id).
    pub fn settle(&mut self, versions: &Versions, boot: &str) {
        let run = self.run.take();
        let is_new = !self.versions.contains(versions);
        if is_new && !self.versions.is_empty() {
            self.forget();
        } else if let Some(run) = run
            && self.recovery.is_none()
        {
            self.learn(&run, boot);
        }
        self.versions.retain(|known| known != versions);
        self.versions.push(versions.clone());
        let too_many = self.versions.len().saturating_sub(KNOWN_VERSIONS);
        self.versions.drain(..too_many);
    }

    fn learn(&mut self, run: &Run, boot: &str) {
        if run.stage == Stage::Healthy && !run.is_restart {
            self.failed_starts = 0;
        }
        match run.verdict(boot) {
            Verdict::Nothing => {}
            Verdict::Clean if run.is_restart => {}
            Verdict::Clean => (self.failed_starts, self.crashes) = (0, 0),
            Verdict::Sites => {
                (self.failed_starts, self.crashes) = (0, 0);
                self.sites_off.extend(&run.named);
            }
            Verdict::FailedStart => self.failed_starts = self.failed_starts.saturating_add(1),
            Verdict::Crash => self.crashes = self.crashes.saturating_add(1),
        }
        if self.failed_starts >= FAILED_STARTS {
            self.recovery = Some(Reason::FailedStarts);
        } else if self.crashes >= CRASHES {
            self.recovery = Some(Reason::Crashes);
        }
    }

    /// Before this process settles: when the open run of this launch has its number, the client has only
    /// replaced its program, which is no end.
    pub fn continue_as(&mut self, pid: u32, boot: &str) {
        let is_same = |run: &mut Run| run.pid == pid && run.is_open(boot);
        if self.launch == Some(Launch::Begun) {
            self.run.take_if(is_same);
        }
    }

    /// The launcher starts a client now. Every other client until the next launch is one that the client
    /// started itself.
    pub fn launched(&mut self) {
        self.launch = Some(Launch::Waiting);
    }

    /// Whether the launcher is about to write down the end of the run before this process.
    pub(super) fn awaits_end(&self, pid: u32, boot: &str) -> bool {
        let is_open = |run: &Run| run.pid != pid && run.is_open(boot);
        self.launch.is_some() && self.run.as_ref().is_some_and(is_open)
    }

    /// The marker of a client that starts now.
    pub fn begin(&mut self, pid: u32, boot: &str) {
        let is_restart = self.launch == Some(Launch::Begun);
        self.launch = self.launch.map(|_| Launch::Begun);
        self.run = Some(Run {
            pid,
            boot: boot.to_owned(),
            stage: Stage::Loading,
            named: BTreeSet::new(),
            is_restart,
            end: None,
        });
    }

    /// A stage that was reached stays: two threads may report at the same time.
    pub fn set_stage(&mut self, stage: Stage) {
        if let Some(run) = &mut self.run {
            run.stage = run.stage.max(stage);
        }
    }

    /// The site is being installed, or called for the first time.
    pub fn name(&mut self, site: SiteId) {
        if let Some(run) = &mut self.run {
            run.named.insert(Site(site));
        }
    }

    /// The site did well.
    pub fn unname(&mut self, site: SiteId) {
        if let Some(run) = &mut self.run {
            run.named.remove(&Site(site));
        }
    }

    /// The process has ended or is about to. Where the library does not learn the exit code from inside,
    /// it notes code 0, and the launcher then knows better only about the code. A process without a
    /// marker crashed before the library could write one, unless it ended well.
    pub fn end(&mut self, pid: u32, end: End, boot: &str) {
        if self.run.is_none() && end != End::Exit(0) {
            self.begin(pid, boot);
        }
        let Some(run) = self.run.as_mut().filter(|run| run.pid == pid) else {
            return;
        };
        match (run.end, end) {
            (None, _) | (Some(End::Exit(0)), End::Exit(_)) => run.end = Some(end),
            (Some(_), _) => {}
        }
    }

    /// Gives everything that is off a new chance.
    pub fn reset(&mut self) {
        self.forget();
    }

    /// What is running, and which versions were here, stays known.
    fn forget(&mut self) {
        *self = Self {
            versions: std::mem::take(&mut self.versions),
            run: self.run.take(),
            launch: self.launch,
            ..Self::default()
        };
    }

    pub fn ask_for_recovery(&mut self) {
        self.recovery = Some(Reason::Asked);
    }

    pub fn recovery(&self) -> Option<Reason> {
        self.recovery
    }

    /// Whether the client broke while this site started.
    pub fn is_off(&self, site: SiteId) -> bool {
        self.sites_off.contains(&Site(site))
    }

    pub fn run(&self) -> Option<&Run> {
        self.run.as_ref()
    }
}
