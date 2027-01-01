//! Runs the functions of a library: as they are, step by step, and hooked.

use std::arch::asm;
use std::ffi::{CString, c_int, c_void};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use iced_x86::{Decoder, DecoderOptions, FlowControl};

/// As in the C source.
#[repr(C)]
pub struct Context([usize; 4]);

pub type Function = unsafe extern "C" fn(*const u8, i64, *mut Context) -> i64;
type Prepare = unsafe extern "C" fn(*mut Context);

/// What a hook may replace.
const FIRST_BYTES: usize = 9;

/// The steps of the programs: 1 ends, and so do all that no function knows.
const STEPS: [&[u8]; 8] = [
    &[1],
    &[2, 1],
    &[3, 4, 5, 1],
    &[5, 5, 4, 3, 2, 1],
    &[4, 2, 3, 5, 2, 2, 1],
    &[2, 3, 2, 3, 2, 3, 4, 4, 1],
    &[5, 2, 5, 3, 5, 4, 5, 5, 1],
    &[3, 3, 3, 2, 1],
];

pub struct Library(*mut c_void);

impl Library {
    pub fn open(path: &Path) -> Self {
        let path = CString::new(path.to_str().expect("UTF-8")).expect("no zero");
        // SAFETY: the library was just made by the test and runs nothing when it is loaded.
        let library = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW) };
        assert!(!library.is_null(), "{path:?} is loaded");
        Self(library)
    }

    fn address(&self, name: &str) -> usize {
        let name = CString::new(name).expect("no zero");
        // SAFETY: a loaded library and a name that ends with zero.
        let address = unsafe { libc::dlsym(self.0, name.as_ptr()) };
        assert!(!address.is_null(), "{name:?} is in the library");
        PREPARE.store(
            // SAFETY: as above.
            unsafe { libc::dlsym(self.0, c"prepare".as_ptr()) } as usize,
            Ordering::Relaxed,
        );
        address as usize
    }

    pub fn function(&self, name: &str) -> Function {
        // SAFETY: the generator gives every function this signature.
        unsafe { std::mem::transmute::<usize, Function>(self.address(name)) }
    }
}

static PREPARE: AtomicUsize = AtomicUsize::new(0);

fn context() -> Context {
    let mut context = Context([0; 4]);
    // SAFETY: `prepare` of the library fills the structure.
    unsafe {
        let prepare = std::mem::transmute::<usize, Prepare>(PREPARE.load(Ordering::Relaxed));
        prepare(&mut context);
    }
    context
}

pub struct Program {
    pub function: Function,
    pub length: usize,
}

impl Program {
    fn run(&self, call: impl Fn(*const u8, i64, *mut Context) -> i64) -> Vec<(i64, usize)> {
        STEPS
            .iter()
            .flat_map(|steps| [0, 1, 77].map(|start| (steps, start)))
            .map(|(steps, start)| {
                let mut context = context();
                // Bytes behind the end, for a look ahead.
                let steps: Vec<u8> = steps.iter().copied().chain([1; 8]).collect();
                (call(steps.as_ptr(), start, &mut context), context.0[3])
            })
            .collect()
    }

    /// The results for all programs, and what they leave in the context.
    pub fn results(&self) -> Vec<(i64, usize)> {
        // SAFETY: the steps end the function.
        self.run(|steps, start, context| unsafe { (self.function)(steps, start, context) })
    }

    /// Runs the function one instruction after the other. Names the place where a computed jump of the
    /// function itself leads into its first bytes.
    pub fn computed_jump_into_the_first_bytes(&self) -> Option<String> {
        install_the_watcher();
        let start = self.function as usize;
        START.store(start, Ordering::Relaxed);
        END.store(start + self.length, Ordering::Relaxed);
        FOUND.store(0, Ordering::Relaxed);
        self.run(|steps, number, context| {
            BEFORE.store(0, Ordering::Relaxed);
            // SAFETY: as in `results`; the trap flag only makes the processor call the watcher.
            unsafe { step_through(self.function, steps, number, context) }
        });
        let found = FOUND.load(Ordering::Relaxed);
        (found != 0).then(|| format!("jump at +{:#x}", found - start))
    }

    /// Compares the results behind a hook, which has to run once for each call.
    pub fn hooked(&self, expected: &[(i64, usize)]) -> &'static str {
        hook::compare(self, expected)
    }
}

static START: AtomicUsize = AtomicUsize::new(0);
static END: AtomicUsize = AtomicUsize::new(0);
/// Where the last instruction was.
static BEFORE: AtomicUsize = AtomicUsize::new(0);
/// The first jump that leads into the first bytes.
static FOUND: AtomicUsize = AtomicUsize::new(0);

extern "C" fn watch(_: c_int, _: *mut libc::siginfo_t, context: *mut c_void) {
    // SAFETY: the system gives the state of the thread that it stopped.
    let registers = unsafe { &(*context.cast::<libc::ucontext_t>()).uc_mcontext.gregs };
    let now = usize::try_from(registers[libc::REG_RIP as usize]).unwrap_or(0);
    let before = BEFORE.swap(now, Ordering::Relaxed);
    let start = START.load(Ordering::Relaxed);
    let is_own = (start..END.load(Ordering::Relaxed)).contains(&before);
    if is_own && (start..start + FIRST_BYTES).contains(&now) && is_computed_jump(before) {
        let _ = FOUND.compare_exchange(0, before, Ordering::Relaxed, Ordering::Relaxed);
    }
}

fn is_computed_jump(address: usize) -> bool {
    // SAFETY: an instruction that just ran; the library goes on far behind it.
    let code = unsafe { std::slice::from_raw_parts(address as *const u8, 15) };
    let instruction = Decoder::with_ip(64, code, address as u64, DecoderOptions::NONE).decode();
    instruction.flow_control() == FlowControl::IndirectBranch
}

fn install_the_watcher() {
    static IS_INSTALLED: AtomicBool = AtomicBool::new(false);
    if IS_INSTALLED.swap(true, Ordering::Relaxed) {
        return;
    }
    // SAFETY: the action is filled in, and the handler only reads memory and uses atomic numbers.
    let result = unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = watch as *const () as usize;
        action.sa_flags = libc::SA_SIGINFO;
        libc::sigaction(libc::SIGTRAP, &action, std::ptr::null_mut())
    };
    assert_eq!(result, 0, "the watcher is installed");
}

/// Calls the function with the trap flag set.
///
/// # Safety
/// As for a call of the function.
unsafe fn step_through(
    function: Function,
    steps: *const u8,
    start: i64,
    context: *mut Context,
) -> i64 {
    let result: i64;
    // SAFETY: the flags are changed and put back around a call like any other.
    unsafe {
        asm!(
            "pushfq",
            "or qword ptr [rsp], 0x100",
            "popfq",
            "call {function}",
            "pushfq",
            "and qword ptr [rsp], -0x101",
            "popfq",
            function = in(reg) function,
            in("rdi") steps,
            in("rsi") start,
            in("rdx") context,
            lateout("rax") result,
            clobber_abi("C"),
        );
    }
    result
}

mod hook {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use lyracord_hook::{Hook, OutsideJumps, Target, abort_on_unwind};

    use super::{Context, Function, Program};

    type Original = unsafe extern "C-unwind" fn(*const u8, i64, *mut Context) -> i64;

    static ORIGINAL: Mutex<Option<Original>> = Mutex::new(None);
    static RUNS: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" fn detour(steps: *const u8, start: i64, context: *mut Context) -> i64 {
        RUNS.fetch_add(1, Ordering::Relaxed);
        let original = ORIGINAL.lock().expect("no panic").expect("a hook");
        // SAFETY: the arguments of the call that was redirected.
        abort_on_unwind(|| unsafe { original(steps, start, context) })
    }

    pub fn compare(program: &Program, expected: &[(i64, usize)]) -> &'static str {
        // SAFETY: that nothing else leads into the first bytes is what this test checks.
        let outside = unsafe { OutsideJumps::searched(&[]) };
        let target = Target::new(program.function, program.length, outside);
        // SAFETY: as above; the process has one thread that runs the function, and the signatures agree.
        let hook = match unsafe { Hook::install(target, detour as Function) } {
            Ok(hook) => hook,
            Err(_) => return "refused",
        };
        *ORIGINAL.lock().expect("no panic") = Some(hook.original());
        RUNS.store(0, Ordering::Relaxed);
        let results = program.results();
        let runs = RUNS.load(Ordering::Relaxed);
        // SAFETY: no thread runs the function.
        let removed = unsafe { hook.remove() };
        assert!(removed.is_ok(), "the hook is removed");
        if results != expected {
            "WRONG: another result behind the hook"
        } else if runs != expected.len() {
            "WRONG: the hook ran again inside a call"
        } else {
            "hooked"
        }
    }
}
