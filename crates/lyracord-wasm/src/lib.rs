//! Sandbox for third-party WebAssembly plugins.
#[cfg(test)]
extern crate self as lyracord_wasm;
#[cfg(test)]
#[path = "../tests/guests/mod.rs"]
pub mod test_guests;

#[cfg(test)]
mod activation_tests;
mod admission;
mod advice;
pub use advice::failure_with_next_step;
mod clock;
mod compiler;
mod error;
mod failures;
mod foreign;
mod helper_process;
mod manifest;
mod wire;
pub use error::{ManifestProblem, SandboxError};
mod discovery;
mod guest;
#[cfg(test)]
mod helper_tests;
mod imports;
mod services;
#[cfg(test)]
mod tests;
pub use discovery::{Discovery, Installed, PluginFiles, installed};
pub use failures::{FailureMemory, hexadecimal};
pub use foreign::{clean, quoted};
pub use guest::{ComponentPlugin, RAN_TOO_LONG};
pub use manifest::{API_VERSION, parse_manifest};
pub use services::{LogLine, PluginServices};

use std::sync::{Arc, atomic::AtomicUsize};
use std::time::Duration;
use wasmtime::Engine;
use wire::COMPONENT_BYTES;

/// Pulley runtime and its pinned compiler companion. Open off the interface thread.
#[derive(Clone)]
pub struct Sandbox(Arc<Runtime>);

struct Runtime {
    #[cfg(test)]
    activation_probe: std::sync::Mutex<Option<activation_tests::Probe>>,
    engine: Engine,
    helper: helper_process::Program,
    failures: Option<FailureMemory>,
    clock: Arc<clock::Clock>,
    enabled: AtomicUsize,
    compilers: Arc<compiler::slots::Slots>,
    registrations: Arc<AtomicUsize>,
    #[cfg(test)]
    compiler_waiting: std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>>,
}

/// Where the build of this crate left the compiler helper. It exists only on the machine that
/// built Lyracord, and [`Sandbox::open`] checks its content like that of an installed one.
pub fn built_helper() -> &'static std::path::Path {
    std::path::Path::new(env!("LYRACORD_BUILT_HELPER"))
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.clock.end();
    }
}

struct WorkerPermit(Arc<AtomicUsize>);
impl WorkerPermit {
    fn take(count: &Arc<AtomicUsize>, limit: usize) -> Option<Self> {
        count
            .try_update(
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
                |n| (n < limit).then_some(n + 1),
            )
            .ok()
            .map(|_| Self(count.clone()))
    }
}
impl Drop for WorkerPermit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

impl Sandbox {
    /// `path` is the canonical absolute path supplied by the installer/host,
    /// never a setting or a path from a plugin manifest. A readiness handshake
    /// tests the executable and protocol without receiving or compiling guest bytes.
    /// # Errors
    /// Returns an error instead of falling back to native code.
    pub fn open(path: &std::path::Path) -> Result<Self, SandboxError> {
        Self::open_with(path, compiler::slots::shared(), None)
    }

    /// Like [`open`](Self::open), but does not prepare a file again that failed before. For the
    /// client; an author's check always tries.
    /// # Errors
    /// Those of [`open`](Self::open).
    pub fn open_remembering(
        path: &std::path::Path,
        failures: FailureMemory,
    ) -> Result<Self, SandboxError> {
        Self::open_with(path, compiler::slots::shared(), Some(failures))
    }

    fn open_with(
        path: &std::path::Path,
        compilers: Arc<compiler::slots::Slots>,
        failures: Option<FailureMemory>,
    ) -> Result<Self, SandboxError> {
        let helper = helper_process::Program::open(path)?;
        {
            let _slot = compilers.acquire(|| {});
            helper.ready()?;
        }
        let config = wire::config().map_err(|_| SandboxError::Interpreter)?;
        let engine = Engine::new(&config).map_err(|_| SandboxError::Interpreter)?;
        let runtime = Arc::new(Runtime {
            #[cfg(test)]
            activation_probe: Default::default(),
            engine,
            helper,
            failures,
            clock: Arc::default(),
            enabled: AtomicUsize::new(0),
            compilers,
            registrations: Default::default(),
            #[cfg(test)]
            compiler_waiting: Default::default(),
        });
        let (clock, engine) = (runtime.clock.clone(), runtime.engine.clone());
        std::thread::Builder::new()
            .name("lyracord-epoch".into())
            .spawn(move || {
                clock.run(|| {
                    std::thread::sleep(Duration::from_millis(2));
                    engine.increment_epoch();
                });
            })
            .map_err(|_| SandboxError::Interpreter)?;
        Ok(Self(runtime))
    }

    #[cfg(test)]
    fn new() -> Result<Self, SandboxError> {
        Self::open_with(built_helper(), Default::default(), None)
    }

    /// Like [`prepare`](Self::prepare), unless this very file failed before.
    fn prepare_once(
        &self,
        sha256: &[u8; 32],
        bytes: &[u8],
    ) -> Result<helper_process::TrustedArtifact, SandboxError> {
        if let Some(failures) = &self.0.failures {
            failures.recall(sha256)?;
        }
        self.prepare(bytes)
            .inspect_err(|error| self.remember(sha256, error))
    }

    fn remember(&self, sha256: &[u8; 32], error: &SandboxError) {
        if let Some(failures) = &self.0.failures {
            failures.remember(sha256, error);
        }
    }

    /// # Errors
    /// Refuses malformed components and files larger than 4 MiB.
    fn prepare(&self, bytes: &[u8]) -> Result<helper_process::TrustedArtifact, SandboxError> {
        if bytes.len() > COMPONENT_BYTES {
            return Err(SandboxError::FileLimit(COMPONENT_BYTES));
        }
        admission::check(bytes)?;
        self.0.helper.prepare(bytes, |_pid| {
            #[cfg(test)]
            activation_tests::reach(self, activation_tests::Point::Helper(_pid), None);
        })
    }
    #[cfg(test)]
    fn compile(&self, bytes: &[u8]) -> Result<wasmtime::component::Component, SandboxError> {
        let _slot = self.0.compilers.acquire(|| {});
        self.prepare(bytes)?.load(&self.0.engine)
    }
}
