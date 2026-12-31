pub(crate) mod slots;
use crate::{Sandbox, SandboxError};
use std::{sync::mpsc, time::Duration};

/// Never hold an engine lock while waiting. The supervisor kills and reaps
/// the child on deadline; only afterwards is the FIFO permit returned.
impl Sandbox {
    pub(crate) fn compile_on_worker<T: Send + 'static>(
        &self,
        job: impl FnOnce() -> Result<T, SandboxError> + Send + 'static,
    ) -> Result<T, SandboxError> {
        self.worker(None, job)
    }

    fn worker<T: Send + 'static>(
        &self,
        wait: Option<Duration>,
        job: impl FnOnce() -> Result<T, SandboxError> + Send + 'static,
    ) -> Result<T, SandboxError> {
        let permit = self.0.compilers.acquire(|| {
            #[cfg(test)]
            if let Some(tx) = self.0.compiler_waiting.lock().unwrap().as_ref() {
                tx.send(()).unwrap();
            }
        });
        let (send, recv) = mpsc::sync_channel(1);
        #[cfg(test)]
        let sandbox = self.clone();
        std::thread::Builder::new()
            .name("lyracord-compile".into())
            .spawn(move || {
                let result = job();
                drop(permit);
                #[cfg(test)]
                crate::activation_tests::reach(
                    &sandbox,
                    crate::activation_tests::Point::Publish,
                    None,
                );
                drop(send.send(result));
            })
            .map_err(|_| SandboxError::CompilerUnavailable)?;
        let Some(wait) = wait else {
            return recv.recv().map_err(|_| SandboxError::CompilerUnavailable)?;
        };
        recv.recv_timeout(wait).map_err(|e| match e {
            mpsc::RecvTimeoutError::Disconnected => SandboxError::CompilerUnavailable,
            mpsc::RecvTimeoutError::Timeout => SandboxError::CompileTimeout,
        })?
    }
}

#[cfg(test)]
impl Sandbox {
    pub(crate) fn occupy_compilers(&self) -> impl Send + use<> {
        std::array::from_fn::<_, 2, _>(|_| self.0.compilers.acquire(|| {}))
    }
}

#[test]
fn all_32_approved_plugins_start_even_if_compilation_is_initially_busy() {
    use crate::{PluginServices, test_guests};
    use lyracord_core::{
        engine::{Engine, PluginState},
        settings::SettingsStore,
    };
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("plugins");
    for i in 0..32 {
        test_guests::write(&dir, &format!("guest-{i:02}"), ("@ENABLE@", ""));
    }
    let sandbox = Sandbox::new().unwrap();
    let plugins = test_guests::load(&sandbox, &dir);
    let svc = PluginServices::open(
        &tmp.path().join("store"),
        plugins.iter().map(|p| &p.manifest().id),
    )
    .unwrap();
    let engine = Engine::new(svc);
    engine.set_ready_sites(lyracord_api::SiteId::ALL.into());
    let store = SettingsStore::new(tmp.path().join("settings"));
    let settings = store
        .update(|e| {
            for p in &plugins {
                let m = p.manifest();
                e.consent_component(&m.id, p.sha256(), &m.permissions);
                e.set_wanted(&m.id, true);
            }
            Ok(())
        })
        .unwrap()
        .settings;
    engine.update_settings(|| Ok::<_, ()>(settings)).unwrap();
    let (observed, waiting) = mpsc::channel();
    *sandbox.0.compiler_waiting.lock().unwrap() = Some(observed);
    let mut releases = Vec::new();
    for _ in 0..2 {
        let (go, gate) = mpsc::channel();
        releases.push(go);
        assert!(matches!(
            sandbox.worker(Some(Duration::ZERO), move || {
                gate.recv().unwrap();
                Ok(())
            }),
            Err(SandboxError::CompileTimeout)
        ));
    }
    for (batch, group) in plugins.chunks(4).enumerate() {
        let handles: Vec<_> = group.iter().map(|p| p.register(&engine).unwrap()).collect();
        if batch == 0 {
            for _ in 0..4 {
                waiting.recv_timeout(Duration::from_secs(30)).unwrap();
            }
            for go in releases.drain(..) {
                go.send(()).unwrap();
            }
        }
        for handle in handles {
            handle.join().unwrap().unwrap();
        }
    }
    assert_eq!(
        engine
            .plugins()
            .iter()
            .filter(|p| p.state == PluginState::Enabled)
            .count(),
        32
    );
}

#[test]
fn compile_permit_is_free_at_publication_not_after_result_delivery() {
    let sandbox = Sandbox::new().unwrap();
    let slots = sandbox.0.compilers.clone();
    let (seen, at_publish) = mpsc::channel();
    *sandbox.0.activation_probe.lock().unwrap() = Some(std::sync::Arc::new(move |point, _| {
        if point == crate::activation_tests::Point::Publish {
            seen.send(slots.occupied()).unwrap();
        }
    }));
    assert_eq!(sandbox.compile_on_worker(|| Ok(42)).unwrap(), 42);
    assert_eq!(at_publish.recv().unwrap(), 0);
}

#[test]
fn a_timed_out_worker_neither_blocks_a_peer_nor_gives_back_its_permit_early() {
    let sandbox = Sandbox::new().unwrap();
    let (release, gate) = mpsc::channel();
    let pending = sandbox.worker(Some(Duration::ZERO), move || {
        gate.recv().unwrap();
        Ok(())
    });
    assert!(matches!(pending, Err(SandboxError::CompileTimeout)));
    assert_eq!(sandbox.0.compilers.occupied(), 1);
    assert_eq!(sandbox.compile_on_worker(|| Ok(42)).unwrap(), 42);
    release.send(()).unwrap();
}
