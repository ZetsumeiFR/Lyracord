use super::{Sandbox, State, abi};
use crate::clock::Clock;
use std::sync::Arc;
use std::time::{Duration, Instant};
use wasmtime::{Store, StoreLimitsBuilder};

const MEMORY: usize = 16 << 20;

pub(super) struct Live {
    pub store: Store<State>,
    pub api: abi::Plugin,
}

/// The clock runs from here until the call gives [`State::ticking`] back.
pub(super) fn arm(store: &mut Store<State>, clock: &Arc<Clock>) -> wasmtime::Result<()> {
    store.data_mut().ticking = Some(clock.start());
    store.data_mut().deadline = Instant::now() + Duration::from_millis(20);
    store.set_epoch_deadline(1);
    store.set_fuel(8_000_000)
}

fn arm_activation(store: &mut Store<State>, clock: &Arc<Clock>) -> wasmtime::Result<()> {
    store.data_mut().ticking = Some(clock.start());
    // Off-interface activation is separate from the event site's deadline.
    store.data_mut().deadline = Instant::now() + Duration::from_secs(1);
    store.set_epoch_deadline(1);
    store.set_fuel(16_000_000)
}

fn end_late_calls(store: &mut Store<State>) {
    store.epoch_deadline_callback(|state| {
        Ok(if Instant::now() >= state.data().deadline {
            wasmtime::UpdateDeadline::Interrupt
        } else {
            wasmtime::UpdateDeadline::Continue(1)
        })
    });
}

impl Live {
    pub(super) fn new(
        sandbox: &Sandbox,
        pre: &abi::PluginPre<State>,
        attempt: &lyracord_core::engine::ComponentStart,
    ) -> wasmtime::Result<Option<Self>> {
        let limits = StoreLimitsBuilder::new()
            .memory_size(MEMORY)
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
                ticking: None,
            },
        );
        store.limiter(|s| &mut s.limits);
        // Wasmtime ends the call when this is used up, before any import can answer. So it only
        // has to cover what fits into the guest's memory: imports take texts and lists as
        // references into that memory and compare their length with TRANSFER before copying.
        store.set_hostcall_fuel(2 * MEMORY);
        store.set_max_component_handles(128);
        end_late_calls(&mut store);
        arm_activation(&mut store, &sandbox.0.clock)?;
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
            ticking: None,
        },
    );
    for previous in [0, u64::MAX] {
        store.set_fuel(previous).unwrap();
        arm(&mut store, &sandbox.0.clock).unwrap();
        assert_eq!(store.get_fuel().unwrap(), 8_000_000);
        let before = Instant::now();
        arm_activation(&mut store, &sandbox.0.clock).unwrap();
        assert!(store.data().deadline >= before + Duration::from_secs(1));
        assert!(store.data().deadline <= Instant::now() + Duration::from_secs(1));
        assert_eq!(store.get_fuel().unwrap(), 16_000_000);
    }
}

/// With more fuel than anybody can burn, only the clock ends an endless call.
#[test]
fn the_clock_ends_every_endless_call_however_they_meet() {
    let sandbox = Sandbox::new().unwrap();
    let source = "(component (core module $m (func (export \"f\") (loop $l br $l))) \
                  (core instance $i (instantiate $m)) \
                  (func (export \"f\") (canon lift (core func $i \"f\"))))";
    let component = sandbox.compile(&wat::parse_str(source).unwrap()).unwrap();
    let (done, ended) = std::sync::mpsc::channel();
    for worker in 0..3 {
        let (sandbox, component, done) = (sandbox.clone(), component.clone(), done.clone());
        std::thread::spawn(move || {
            for round in 0..10 {
                let state = State {
                    limits: StoreLimitsBuilder::new().build(),
                    deadline: Instant::now(),
                    ticking: None,
                };
                let mut store = Store::new(&sandbox.0.engine, state);
                end_late_calls(&mut store);
                let linker = wasmtime::component::Linker::new(&sandbox.0.engine);
                arm(&mut store, &sandbox.0.clock).unwrap();
                let guest = linker.instantiate(&mut store, &component).unwrap();
                let call = guest.get_typed_func::<(), ()>(&mut store, "f").unwrap();
                store.data_mut().ticking = None;
                arm(&mut store, &sandbox.0.clock).unwrap();
                // Short calls in between, so that ends and starts of the workers meet.
                let is_short = (worker + round) % 3 == 0;
                store
                    .set_fuel(if is_short { 1_000 } else { u64::MAX })
                    .unwrap();
                let error = call.call(&mut store, ()).unwrap_err();
                let trap = error.downcast_ref::<wasmtime::Trap>();
                if !is_short {
                    assert_eq!(trap, Some(&wasmtime::Trap::Interrupt));
                }
                store.data_mut().ticking = None;
            }
            done.send(()).unwrap();
        });
    }
    for _ in 0..3 {
        ended
            .recv_timeout(Duration::from_secs(60))
            .expect("a call goes on without the clock");
    }
}
