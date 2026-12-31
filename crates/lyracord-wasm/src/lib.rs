//! Sandbox for third-party WebAssembly plugins.
#[cfg(test)]
extern crate self as lyracord_wasm;
#[cfg(test)]
#[path = "../tests/guests/mod.rs"]
pub mod test_guests;

#[cfg(test)]
mod activation_tests;
mod admission;
mod compiler;
mod error;
mod helper_process;
mod wire;
pub use error::SandboxError;
mod discovery;
mod guest;
#[cfg(test)]
mod helper_tests;
mod imports;
mod services;
#[cfg(test)]
mod tests;
pub use discovery::Discovery;
pub use guest::ComponentPlugin;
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
    enabled: AtomicUsize,
    compilers: Arc<compiler::slots::Slots>,
    registrations: Arc<AtomicUsize>,
    #[cfg(test)]
    compiler_waiting: std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>>,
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
        static SLOTS: std::sync::OnceLock<Arc<compiler::slots::Slots>> = std::sync::OnceLock::new();
        Self::open_in_pool(path, SLOTS.get_or_init(Default::default).clone())
    }

    fn open_in_pool(
        path: &std::path::Path,
        compilers: Arc<compiler::slots::Slots>,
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
            enabled: AtomicUsize::new(0),
            compilers,
            registrations: Default::default(),
            #[cfg(test)]
            compiler_waiting: Default::default(),
        });
        let weak = Arc::downgrade(&runtime);
        std::thread::Builder::new()
            .name("lyracord-epoch".into())
            .spawn(move || {
                loop {
                    std::thread::park_timeout(Duration::from_millis(2));
                    let Some(runtime) = weak.upgrade() else { break };
                    runtime.engine.increment_epoch();
                }
            })
            .map_err(|_| SandboxError::Interpreter)?;
        Ok(Self(runtime))
    }

    #[cfg(test)]
    fn new() -> Result<Self, SandboxError> {
        Self::open_in_pool(
            std::path::Path::new(env!("LYRACORD_BUILT_HELPER")),
            Default::default(),
        )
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
