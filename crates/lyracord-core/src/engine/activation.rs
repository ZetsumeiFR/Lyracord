//! Admission for the separate phases of a component's `enable` call.
use super::{Engine, Origin, Shared, Slot, lock};
use lyracord_api::PluginId;
use std::sync::{Arc, Weak};

/// Non-owning handle for an adapter stored inside the engine.
#[derive(Clone)]
pub struct WeakEngine(Weak<Shared>);

impl Engine {
    pub fn downgrade(&self) -> WeakEngine {
        WeakEngine(Arc::downgrade(&self.shared))
    }
}

/// Identifies this enable, not merely this plugin. An off/on cycle cannot
/// renew an older attempt, even if the same bytes and grants are back.
#[derive(Clone)]
pub struct ComponentStart {
    engine: Weak<Shared>,
    slot: Weak<Slot>,
    generation: u64,
}

impl WeakEngine {
    /// Only the registered file, while wanted and currently starting.
    pub fn component_start(&self, id: &PluginId, hash: [u8; 32]) -> Option<ComponentStart> {
        let shared = self.0.upgrade()?;
        let slot = lock(&shared.world).slots.get(id)?.clone();
        if slot.origin != Origin::Component(hash) {
            return None;
        }
        Some(ComponentStart {
            generation: slot.start_generation(&shared)?,
            engine: self.0.clone(),
            slot: Arc::downgrade(&slot),
        })
    }
}

impl ComponentStart {
    /// A phase starts at this check under the slot lock, just as an event
    /// starts at admission. Call immediately before entering that phase.
    /// Waiting for capacity or completing another phase grants no rights.
    pub fn admit(&self) -> bool {
        let (Some(shared), Some(slot)) = (self.engine.upgrade(), self.slot.upgrade()) else {
            return false;
        };
        slot.start_generation(&shared) == Some(self.generation)
    }
}
