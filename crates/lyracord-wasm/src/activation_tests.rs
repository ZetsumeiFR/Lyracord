//! Deterministic pauses at the actual stage boundaries of one test sandbox.
use crate::{ComponentPlugin, PluginServices, Sandbox, test_guests};
use lyracord_core::{
    engine::{Engine, PluginState},
    settings::{Settings, SettingsEdit, SettingsStore},
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Point {
    Slot,
    Compile,
    Helper(u32),
    Publish,
    Compiled,
    Load,
    Instantiate,
    CoreStarted,
    Manifest,
    ManifestReturned,
    Enable,
    Enabled,
    Disable,
    /// Before every call other than the start.
    Armed,
}
type Sample = Option<(u64, Instant)>;
pub(crate) type Probe = Arc<dyn Fn(Point, Sample) + Send + Sync>;
pub(crate) fn reach(s: &Sandbox, p: Point, b: Sample) {
    let hook = s.0.activation_probe.lock().unwrap().clone();
    if let Some(hook) = hook {
        hook(p, b);
    }
}

const WAIT: Duration = Duration::from_secs(30);
struct Fixture {
    sandbox: Sandbox,
    engine: Engine,
    candidate: ComponentPlugin,
    settings: SettingsStore,
    _dir: tempfile::TempDir,
}
impl Fixture {
    fn new(change: (&str, &str)) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("plugins");
        test_guests::write(&dir, "guest", change);
        let sandbox = Sandbox::new().unwrap();
        let candidate = test_guests::load(&sandbox, &dir).pop().unwrap();
        let svc =
            PluginServices::open(&tmp.path().join("storage"), [&candidate.manifest().id]).unwrap();
        let engine = Engine::new(svc);
        engine.set_ready_sites(lyracord_api::SiteId::ALL.into());
        let settings = SettingsStore::new(tmp.path().join("settings"));
        let f = Self {
            sandbox,
            engine,
            candidate,
            settings,
            _dir: tmp,
        };
        let m = f.candidate.manifest();
        f.apply(f.save(|e| {
            e.consent_component(&m.id, f.candidate.sha256(), &m.permissions);
            e.set_wanted(&m.id, true);
        }));
        f
    }
    fn save(&self, change: impl FnOnce(&mut SettingsEdit<'_>)) -> Settings {
        self.settings
            .update(|e| {
                change(e);
                Ok(())
            })
            .unwrap()
            .settings
    }
    fn apply(&self, s: Settings) {
        self.engine.update_settings(|| Ok::<_, ()>(s)).unwrap();
    }
    fn probe(&self, f: impl Fn(Point, Sample) + Send + Sync + 'static) {
        *self.sandbox.0.activation_probe.lock().unwrap() = Some(Arc::new(f));
    }
}

#[derive(Clone, Copy, Debug)]
enum Change {
    Withdraw,
    ReplaceDigest,
    RemovePermission,
    Off,
    OffOn,
}
fn ordered(stop: Option<Point>, change: Change) {
    let f = Fixture::new(("@ENABLE@", ""));
    let m = f.candidate.manifest();
    let changed = f.save(|e| match change {
        Change::Withdraw => e.revoke_permissions(&m.id),
        Change::ReplaceDigest => e.consent_component(&m.id, [99; 32], &m.permissions),
        Change::RemovePermission => {
            e.consent_component(&m.id, f.candidate.sha256(), &Default::default())
        }
        Change::Off | Change::OffOn => e.set_wanted(&m.id, false),
    });
    let on = matches!(change, Change::OffOn).then(|| f.save(|e| e.set_wanted(&m.id, true)));
    let (arrive, arrived) = mpsc::channel();
    let (go, resume) = mpsc::channel();
    let resume = Mutex::new(resume);
    let once = AtomicBool::new(true);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let trace = seen.clone();
    f.probe(move |p, _| {
        if p == Point::Publish {
            return;
        }
        trace.lock().unwrap().push(p);
        if Some(p) == stop && once.swap(false, Ordering::Relaxed) {
            arrive.send(()).unwrap();
            resume.lock().unwrap().recv_timeout(WAIT).unwrap();
        }
    });
    // None pauses the real FIFO instead of pausing just before a stage check.
    let occupied = stop.is_none().then(|| f.sandbox.occupy_compilers());
    let (notice, queued) = mpsc::channel();
    *f.sandbox.0.compiler_waiting.lock().unwrap() = Some(notice);
    let job = f.candidate.register(&f.engine).unwrap();
    if stop.is_some() {
        arrived.recv_timeout(WAIT).unwrap()
    } else {
        queued.recv_timeout(WAIT).unwrap()
    }
    f.apply(changed);
    if let Some(on) = on {
        f.apply(on);
    }
    if stop.is_some() {
        go.send(()).unwrap();
    }
    drop(occupied);
    job.join().unwrap().unwrap();
    assert_eq!(
        f.sandbox.0.enabled.load(Ordering::Acquire),
        usize::from(matches!(change, Change::OffOn))
    );
    let trace = seen.lock().unwrap();
    let state = &f.engine.plugins()[0].state;
    if matches!(change, Change::OffOn) {
        assert_eq!(
            &trace[..3],
            &[Point::Slot, Point::Slot, Point::Compile],
            "{trace:?}"
        );
        assert_eq!(trace.iter().filter(|&&p| p == Point::Enabled).count(), 1);
        assert_eq!(*state, PluginState::Enabled);
    } else {
        assert_eq!(
            trace.last(),
            Some(&stop.unwrap_or(Point::Slot)),
            "{change:?}: {trace:?}"
        );
        match change {
            Change::Off => assert_eq!(*state, PluginState::Disabled),
            Change::Withdraw | Change::ReplaceDigest => assert!(
                matches!(state,PluginState::Unavailable{reason} if reason.contains("consent")),
                "{state:?}"
            ),
            Change::RemovePermission => assert!(
                matches!(state,PluginState::Unavailable{reason} if reason.contains("permission")),
                "{state:?}"
            ),
            Change::OffOn => unreachable!(),
        }
    }
}
#[test]
fn withdrawal_at_each_start_boundary_stops_the_old_attempt() {
    for stop in [
        None,
        Some(Point::Slot),
        Some(Point::Compiled),
        Some(Point::Instantiate),
        Some(Point::Manifest),
        Some(Point::Enable),
    ] {
        ordered(stop, Change::Withdraw);
    }
}
#[test]
fn current_digest_and_permissions_are_required_after_compiling() {
    for c in [Change::ReplaceDigest, Change::RemovePermission] {
        ordered(Some(Point::Compiled), c);
    }
}

#[test]
fn withdrawal_while_helper_runs_does_not_load_its_reply() {
    let f = Fixture::new(("@ENABLE@", ""));
    let revoked = f.save(|e| e.revoke_permissions(&f.candidate.manifest().id));
    let (here, started) = mpsc::channel();
    let (go, run) = mpsc::channel();
    let run = Mutex::new(run);
    let loaded = Arc::new(AtomicBool::new(false));
    let load = loaded.clone();
    f.probe(move |point, _| match point {
        Point::Helper(_) => {
            here.send(()).unwrap();
            run.lock().unwrap().recv_timeout(WAIT).unwrap();
        }
        Point::Load => load.store(true, Ordering::Relaxed),
        _ => {}
    });
    let handle = f.candidate.register(&f.engine).unwrap();
    started.recv_timeout(WAIT).unwrap();
    f.apply(revoked);
    go.send(()).unwrap();
    handle.join().unwrap().unwrap();
    assert!(!loaded.load(Ordering::Relaxed));
    assert!(
        matches!(&f.engine.plugins()[0].state,PluginState::Unavailable{reason} if reason.contains("consent"))
    );
}
#[test]
fn switch_off_while_queued_is_not_a_fault() {
    ordered(None, Change::Off);
}
#[test]
fn switch_off_then_on_while_queued_starts_only_the_new_attempt() {
    ordered(None, Change::OffOn);
}

mod budget;
