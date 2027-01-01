use crate::{
    PluginFiles, Sandbox, SandboxError,
    imports::{self, State, TRANSFER},
};
use lyracord_api::{
    Host, Manifest, MessageKind, MessageSend, Plugin, PluginError, Typing, UploadName, Verdict,
};
use lyracord_core::engine::WeakEngine;
use std::convert::Infallible;
use std::sync::{Arc, atomic::Ordering};
use std::time::Instant;
use wasmtime::component::{Component, Linker};
macro_rules! checkpoint {
    ($sandbox:expr, $stage:ident $(,$store:expr)?) => {{
        #[cfg(test)]
        { crate::activation_tests::reach($sandbox,crate::activation_tests::Point::$stage,checkpoint!(@sample $($store)?)); }
    }};
    (@sample) => {None};
    (@sample $store:expr) => {{
        assert!($store.data().ticking.is_some(), "a call without the clock");
        Some(($store.get_fuel().unwrap(),$store.data().deadline))
    }};
}
mod fault;
mod live;
mod start;
pub use fault::RAN_TOO_LONG;
use fault::{TextLimit, describe};
use live::{Live, arm};

mod abi {
    wasmtime::component::bindgen!({path:"../../wit",world:"plugin"});
}

/// A metadata-only candidate. Only the engine calls into its private executable adapter.
#[derive(Clone)]
pub struct ComponentPlugin {
    sandbox: Sandbox,
    manifest: Manifest,
    hash: [u8; 32],
    text: String,
    bytes: Arc<[u8]>,
}

struct Approved {
    candidate: ComponentPlugin,
    engine: WeakEngine,
    pre: Option<abi::PluginPre<State>>,
    live: Option<Live>,
}

impl ComponentPlugin {
    pub(crate) fn candidate(sandbox: Sandbox, files: PluginFiles) -> Self {
        Self {
            sandbox,
            manifest: files.manifest,
            hash: files.sha256,
            text: files.text,
            bytes: files.wasm.into(),
        }
    }
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }
    fn link(
        sandbox: &Sandbox,
        component: Component,
    ) -> Result<abi::PluginPre<State>, SandboxError> {
        if component
            .component_type()
            .imports(&sandbox.0.engine)
            .any(|(name, _)| name != "lyracord:plugin/host@1.0.0")
        {
            return Err(SandboxError::Interface);
        }
        let mut linker = Linker::new(&sandbox.0.engine);
        // Lyracord's own side, so not the fault of the file.
        imports::link(&mut linker).map_err(|_| SandboxError::Interpreter)?;
        linker
            .instantiate_pre(&component)
            .and_then(abi::PluginPre::new)
            .map_err(|_| SandboxError::Interface)
    }
    pub fn register(
        &self,
        engine: &lyracord_core::engine::Engine,
    ) -> std::io::Result<std::thread::JoinHandle<Result<(), lyracord_core::engine::RegisterError>>>
    {
        let engine = engine.clone();
        let permit = crate::WorkerPermit::take(&self.sandbox.0.registrations, 4)
            .ok_or(std::io::ErrorKind::WouldBlock)?;
        let origin = lyracord_core::engine::Origin::Component(self.hash);
        let candidate = self.clone();
        std::thread::Builder::new()
            .name("lyracord-activate".into())
            .spawn(move || {
                let _permit = permit;
                engine.register(
                    Box::new(Approved {
                        candidate,
                        engine: engine.downgrade(),
                        pre: None,
                        live: None,
                    }),
                    origin,
                )
            })
    }
    pub fn sha256(&self) -> [u8; 32] {
        self.hash
    }
}
impl Approved {
    fn discard(&mut self) {
        if self.live.take().is_some() {
            self.candidate
                .sandbox
                .0
                .enabled
                .fetch_sub(1, Ordering::AcqRel);
        }
    }
    fn invoke<T>(
        &mut self,
        host: &dyn Host,
        f: impl FnOnce(&mut Live) -> wasmtime::Result<T>,
    ) -> Result<T, PluginError> {
        let sandbox = self.candidate.sandbox.clone();
        self.call_armed(host, |live| {
            arm(&mut live.store, &sandbox.0.clock)?;
            checkpoint!(&sandbox, Armed, live.store);
            f(live)
        })
    }
    fn call_armed<T>(
        &mut self,
        host: &dyn Host,
        f: impl FnOnce(&mut Live) -> wasmtime::Result<T>,
    ) -> Result<T, PluginError> {
        let live = self
            .live
            .as_mut()
            .ok_or_else(|| PluginError("is not running".into()))?;
        let result = imports::with(host, || f(live)).and_then(|value| {
            if Instant::now() < live.store.data().deadline {
                Ok(value)
            } else {
                Err(wasmtime::Trap::Interrupt.into())
            }
        });
        live.store.data_mut().ticking = None;
        if result.is_err() {
            self.discard();
        }
        result.map_err(|error| describe(&error))
    }
}

impl Drop for Approved {
    fn drop(&mut self) {
        self.discard();
    }
}
fn verdict(answer: Result<Option<String>, ()>) -> wasmtime::Result<Verdict<String>> {
    match answer {
        Ok(None) => Ok(Verdict::Pass),
        Err(()) => Ok(Verdict::Block),
        Ok(Some(s)) if s.len() <= TRANSFER => Ok(Verdict::Replace(s)),
        Ok(Some(_)) => Err(TextLimit.into()),
    }
}

impl Plugin for Approved {
    fn manifest(&self) -> &Manifest {
        &self.candidate.manifest
    }
    fn enable(&mut self, host: &dyn Host) -> Result<(), PluginError> {
        self.activate(host)
    }
    fn disable(&mut self, host: &dyn Host) -> Result<(), PluginError> {
        if self.live.is_none() {
            return Ok(());
        }
        checkpoint!(&self.candidate.sandbox, Disable);
        let result = self.invoke(host, |l| l.api.call_disable(&mut l.store));
        self.discard();
        result
    }
    fn settings_changed(&mut self, host: &dyn Host) -> Result<(), PluginError> {
        self.invoke(host, |l| l.api.call_settings_changed(&mut l.store))
    }
    fn message_send(
        &mut self,
        host: &dyn Host,
        e: &MessageSend,
    ) -> Result<Verdict<String>, PluginError> {
        self.invoke(host, |l| {
            if e.text.len() > TRANSFER {
                return Err(TextLimit.into());
            }
            verdict(l.api.call_message_send(
                &mut l.store,
                e.channel.0,
                e.kind == MessageKind::Edit,
                &e.text,
            )?)
        })
    }
    fn upload_name(
        &mut self,
        host: &dyn Host,
        e: &UploadName,
    ) -> Result<Verdict<String>, PluginError> {
        self.invoke(host, |l| {
            if e.name.len() > TRANSFER {
                return Err(TextLimit.into());
            }
            verdict(l.api.call_upload_name(&mut l.store, &e.name)?)
        })
    }
    fn typing(&mut self, host: &dyn Host, e: &Typing) -> Result<Verdict<Infallible>, PluginError> {
        self.invoke(host, |l| {
            l.api
                .call_typing(&mut l.store, e.channel.0)
                .map(|block| if block { Verdict::Block } else { Verdict::Pass })
        })
    }
}
