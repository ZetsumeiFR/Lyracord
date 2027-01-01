use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::gate::close_all;
use crate::runtime::task::{Task, forget_dispatcher, keep, use_post};
use crate::runtime::thread::{Answer, NotRun, Phase, is_interface_thread, post, run};

/// Far longer than anything here takes.
const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Queue {
    tasks: VecDeque<usize>,
    /// The loop takes nothing any more, and whatever comes is forgotten.
    has_ended: bool,
}

/// What the client shares: the counts, and the dispatcher behind them.
#[repr(C)]
struct Shared {
    owners: AtomicUsize,
    others: AtomicUsize,
    dispatcher: Dispatcher,
}

#[derive(Default)]
struct Dispatcher {
    queue: Mutex<Queue>,
    changed: Condvar,
    /// The loop took a task.
    taken: Condvar,
}

unsafe extern "C-unwind" fn take(dispatcher: *const c_void, task: *mut Task, urgency: u8) {
    assert_eq!(urgency, 2);
    // SAFETY: the tests give the dispatcher of a `Client`.
    let dispatcher = unsafe { &*dispatcher.cast::<Dispatcher>() };
    let mut queue = dispatcher.queue.lock().unwrap();
    if !queue.has_ended {
        queue.tasks.push_back(task.expose_provenance());
        dispatcher.changed.notify_all();
    }
}

/// Drops a task as the client does when its queue is dropped: the same steps on the same words.
unsafe fn drop_task(task: *mut Task) {
    const CLOSED: usize = 8;
    // SAFETY: as the client does it.
    unsafe {
        let methods = (*task).methods;
        (*task).state.fetch_or(CLOSED, Ordering::AcqRel);
        (methods.cancel)(task);
        (*task).state.fetch_and(!1, Ordering::AcqRel);
        let before = (*task).state.fetch_sub(0x100, Ordering::AcqRel);
        assert_eq!(before & !0xef, 0x100, "the queue is the only owner");
        (methods.destroy)(task);
    }
}

/// A client with an event loop. One at a time, because Lyracord knows only one.
struct Client {
    shared: Arc<Shared>,
    event_loop: Option<JoinHandle<()>>,
    _one: MutexGuard<'static, ()>,
}

impl Client {
    fn start() -> Self {
        static ONE: Mutex<()> = Mutex::new(());
        static ONCE: Once = Once::new();
        let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        ONCE.call_once(|| {
            assert_eq!(post(|| ()), Err(NotRun::Missing));
            assert!(use_post(take));
        });
        forget_dispatcher();
        assert_eq!(post(|| ()), Err(NotRun::TooEarly));
        assert!(!is_interface_thread());
        let shared = Arc::new(Shared {
            owners: AtomicUsize::new(1),
            others: AtomicUsize::new(1),
            dispatcher: Dispatcher::default(),
        });
        let (ready, is_ready) = channel();
        let of_loop = Arc::clone(&shared);
        let event_loop = std::thread::spawn(move || {
            // SAFETY: the counts come first, and the object outlives the test.
            unsafe { keep(Arc::as_ptr(&of_loop).cast()) };
            ready.send(()).unwrap();
            while let Some(task) = next(&of_loop.dispatcher) {
                // SAFETY: a task of `take`, run once.
                assert!(!unsafe { ((*task).methods.run)(task) });
            }
        });
        is_ready.recv().unwrap();
        Self {
            shared,
            event_loop: Some(event_loop),
            _one: one,
        }
    }

    /// Ends the loop. What still waits is dropped.
    fn end(&mut self) {
        let waiting = {
            let mut queue = self.shared.dispatcher.queue.lock().unwrap();
            queue.has_ended = true;
            std::mem::take(&mut queue.tasks)
        };
        self.shared.dispatcher.changed.notify_all();
        for task in waiting {
            // SAFETY: a task of `take` that never ran.
            unsafe { drop_task(std::ptr::with_exposed_provenance_mut(task)) };
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.end();
        if let Some(event_loop) = self.event_loop.take() {
            let result = event_loop.join();
            assert!(result.is_ok() || std::thread::panicking());
        }
    }
}

fn next(dispatcher: &Dispatcher) -> Option<*mut Task> {
    let queue = dispatcher.queue.lock().unwrap();
    let is_idle = |queue: &mut Queue| queue.tasks.is_empty() && !queue.has_ended;
    let mut queue = dispatcher.changed.wait_while(queue, is_idle).unwrap();
    let task = queue.tasks.pop_front()?;
    dispatcher.taken.notify_all();
    Some(std::ptr::with_exposed_provenance_mut(task))
}

#[test]
fn work_runs_on_the_interface_thread_in_order() {
    let client = Client::start();
    assert_eq!(client.shared.owners.load(Ordering::Relaxed), 2, "a share");
    let (send, received) = channel();
    for number in 0..1000 {
        let send = send.clone();
        post(move || send.send((number, is_interface_thread())).unwrap()).unwrap();
    }
    drop(send);
    let expected: Vec<_> = (0..1000).map(|number| (number, true)).collect();
    assert_eq!(received.iter().collect::<Vec<_>>(), expected);
    assert!(!is_interface_thread());
    assert_eq!(run(PATIENCE, || 7), Ok(7));
}

#[test]
fn a_panic_ends_its_own_work_only() {
    let _client = Client::start();
    let failed = run(PATIENCE, || -> u32 {
        panic!("the words of a private message")
    });
    assert_eq!(failed, Err(NotRun::Failed));
    post(|| panic!("the words of a private message")).unwrap();
    assert_eq!(run(PATIENCE, || 7), Ok(7));
}

#[test]
fn on_the_interface_thread_nothing_waits() {
    let _client = Client::start();
    let inner = run(PATIENCE, || run(Duration::ZERO, is_interface_thread));
    assert_eq!(inner, Ok(Ok(true)));
}

#[test]
fn work_that_was_given_up_never_runs() {
    let _client = Client::start();
    let (release, released) = channel::<()>();
    post(move || released.recv().unwrap()).unwrap();
    let ran = Arc::new(AtomicUsize::new(0));
    let late = Arc::clone(&ran);
    let result = run(Duration::ZERO, move || late.fetch_add(1, Ordering::Relaxed));
    assert_eq!(result, Err(NotRun::Late));
    release.send(()).unwrap();
    assert_eq!(run(PATIENCE, || 7), Ok(7), "the thread is free again");
    assert_eq!(ran.load(Ordering::Relaxed), 0);
    assert_eq!(Arc::strong_count(&ran), 1, "the work was dropped");
}

#[test]
fn work_that_began_is_told_from_work_that_did_not() {
    for (phase, expected) in [
        (Phase::Waiting, Err(NotRun::Late)),
        (Phase::Running, Err(NotRun::Unfinished)),
        (Phase::Done(None), Err(NotRun::Failed)),
        (Phase::Done(Some(7)), Ok(7)),
        (Phase::Dropped, Err(NotRun::Ending)),
    ] {
        assert_eq!(Answer::new(phase).wait(Duration::ZERO), expected);
    }
}

#[test]
fn a_client_that_ends_drops_the_work_and_nobody_waits_for_it() {
    let mut client = Client::start();
    let (release, released) = channel::<()>();
    let (hold, held) = channel();
    post(move || {
        hold.send(()).unwrap();
        released.recv().unwrap();
    })
    .unwrap();
    held.recv().unwrap();
    let kept = Arc::new(());
    let in_work = Arc::clone(&kept);
    let waiter = std::thread::spawn(move || run(PATIENCE, move || drop(in_work)));
    let dispatcher = &client.shared.dispatcher;
    let queue = dispatcher.queue.lock().unwrap();
    let is_empty = |queue: &mut Queue| queue.tasks.is_empty();
    drop(dispatcher.changed.wait_while(queue, is_empty).unwrap());
    client.end();
    // The loop still is where it was: nothing but the end of the client answers.
    assert_eq!(waiter.join().unwrap(), Err(NotRun::Ending));
    release.send(()).unwrap();
    assert_eq!(Arc::strong_count(&kept), 1);
}

/// The client takes work without an error and forgets it when its loop has ended.
#[test]
fn an_ended_loop_costs_only_the_time_that_was_allowed() {
    let mut client = Client::start();
    client.end();
    assert_eq!(run(Duration::ZERO, || 7), Err(NotRun::Late));
}

/// Nothing can take back that the process ends, so this happens in one of its own.
#[test]
fn when_the_process_ends_nothing_of_lyracord_runs_any_more() {
    let helper = "runtime::tests::interface::helper_that_ends";
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", helper, "--ignored", "--nocapture"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{text}");
    assert!(text.contains("1 passed"), "{text}");
}

#[test]
#[ignore = "the second process of the test above"]
fn helper_that_ends() {
    let client = Client::start();
    let (release, released) = channel::<()>();
    let (hold, held) = channel();
    let (tell, told) = channel();
    post(move || {
        hold.send(()).unwrap();
        released.recv().unwrap();
        // The client still handles this one, so it asks from the interface thread.
        tell.send((run(PATIENCE, || 7), post(|| ()))).unwrap();
    })
    .unwrap();
    held.recv().unwrap();
    let ran = Arc::new(AtomicUsize::new(0));
    let waiting = Arc::clone(&ran);
    post(move || {
        waiting.fetch_add(1, Ordering::Relaxed);
    })
    .unwrap();
    close_all();
    assert_eq!(run(PATIENCE, || 7), Err(NotRun::Ending));
    assert_eq!(post(|| ()), Err(NotRun::Ending));
    release.send(()).unwrap();
    let refused = (Err(NotRun::Ending), Err(NotRun::Ending));
    assert_eq!(told.recv().unwrap(), refused);
    drop_client_once_idle(client);
    assert_eq!(ran.load(Ordering::Relaxed), 0);
    assert_eq!(Arc::strong_count(&ran), 1, "the work was dropped");
}

/// Ends the loop when it has taken everything, so that it ran the rest itself.
fn drop_client_once_idle(client: Client) {
    let mut queue = client.shared.dispatcher.queue.lock().unwrap();
    while !queue.tasks.is_empty() {
        queue = client.shared.dispatcher.taken.wait(queue).unwrap();
    }
    drop(queue);
    drop(client);
}
