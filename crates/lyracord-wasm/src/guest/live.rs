use super::{Sandbox, State, TRANSFER, abi};
use std::time::{Duration, Instant};
use wasmtime::{Store, StoreLimitsBuilder};

pub(super) struct Live {
    pub store: Store<State>,
    pub api: abi::Plugin,
}

pub(super) fn arm(store: &mut Store<State>) -> wasmtime::Result<()> {
    store.data_mut().deadline = Instant::now() + Duration::from_millis(20);
    store.set_epoch_deadline(1);
    store.set_fuel(8_000_000)
}

fn arm_activation(store: &mut Store<State>) -> wasmtime::Result<()> {
    // Off-interface activation is separate from the event site's deadline.
    store.data_mut().deadline = Instant::now() + Duration::from_secs(1);
    store.set_epoch_deadline(1);
    store.set_fuel(16_000_000)
}

impl Live {
    pub(super) fn new(
        sandbox: &Sandbox,
        pre: &abi::PluginPre<State>,
        attempt: &lyracord_core::engine::ComponentStart,
    ) -> wasmtime::Result<Option<Self>> {
        let limits = StoreLimitsBuilder::new()
            .memory_size(16 << 20)
            .memories(1)
            .tables(2)
            .table_elements(1024)
            .instances(16)
            .trap_on_grow_failure(true)
            .build();
        let mut store = Store::new(
            &sandbox.0.engine,
            State {
                limits,
                deadline: Instant::now(),
            },
        );
        store.limiter(|s| &mut s.limits);
        store.set_hostcall_fuel(TRANSFER);
        store.set_max_component_handles(128);
        store.epoch_deadline_callback(|state| {
            Ok(if Instant::now() >= state.data().deadline {
                wasmtime::UpdateDeadline::Interrupt
            } else {
                wasmtime::UpdateDeadline::Continue(1)
            })
        });
        arm_activation(&mut store)?;
        checkpoint!(sandbox, Instantiate);
        if !attempt.admit() {
            return Ok(None);
        }
        let api = pre.instantiate(&mut store)?;
        checkpoint!(sandbox, CoreStarted, store);
        Ok(Some(Self { api, store }))
    }
}

#[test]
fn each_entry_replaces_remaining_fuel_with_the_bounded_allowance() {
    let sandbox = Sandbox::new().unwrap();
    let mut store = Store::new(
        &sandbox.0.engine,
        State {
            limits: StoreLimitsBuilder::new().build(),
            deadline: Instant::now(),
        },
    );
    for previous in [0, u64::MAX] {
        store.set_fuel(previous).unwrap();
        arm(&mut store).unwrap();
        assert_eq!(store.get_fuel().unwrap(), 8_000_000);
        let before = Instant::now();
        arm_activation(&mut store).unwrap();
        assert!(store.data().deadline >= before + Duration::from_secs(1));
        assert!(store.data().deadline <= Instant::now() + Duration::from_secs(1));
        assert_eq!(store.get_fuel().unwrap(), 16_000_000);
    }
}
