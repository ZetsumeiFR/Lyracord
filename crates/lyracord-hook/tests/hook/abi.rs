//! Compiled functions in a shared library keep their calling convention through the hook: large
//! returns through memory, vector registers, stack arguments and stack alignment.

use std::ffi::CStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use lyracord_hook::{Function, Hook, Target};

use crate::native::{compile, function_len, load, source};
use crate::{abort_on_unwind, fixtures, target};

#[cfg(target_arch = "aarch64")]
type V4 = core::arch::aarch64::float32x4_t;
#[cfg(target_arch = "x86_64")]
type V4 = core::arch::x86_64::__m128;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Big {
    v: [i64; 8],
}

type BigFn = extern "C" fn(i64) -> Big;
type ManyFn = extern "C" fn(f64, f64, f64, f64, f64, f64, f64, f64, f64, f64, i64) -> f64;
type VectorFn = extern "C" fn(V4, V4) -> V4;
type IntFn = extern "C" fn(i64) -> i64;

/// The fixture library, built once per test run below the target's scratch directory.
fn library() -> &'static Path {
    static LIBRARY: OnceLock<PathBuf> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("lyracord-hook-abi-{}.so", std::process::id()));
        compile(&source("abi.c"), &path, &["-shared", "-fPIC"]);
        path
    })
}

/// The address and length of `name` in the fixture library.
fn function<F: Function>(name: &CStr) -> Target<'static, F> {
    let address = load(library(), name);
    let len = function_len(library(), name.to_str().expect("an ASCII name"));
    // SAFETY: the symbol is a function of the C signature `F` mirrors.
    target(unsafe { F::from_address(address) }, len)
}

/// Hooks `target` with `detour`, stores the trampoline in `original`, runs `check`, removes it.
fn hooked<F: Function>(
    target: Target<'_, F>,
    detour: F,
    original: &AtomicUsize,
    check: impl FnOnce(),
) {
    let _code = fixtures::lock();
    // SAFETY: the target is one whole function no other thread runs during the test.
    let hook = unsafe { Hook::install(target, detour) }.expect("the hook installs");
    // SAFETY: `original()` returns a function pointer, which has the size of an address.
    let address = unsafe { std::mem::transmute_copy::<_, usize>(&hook.original()) };
    original.store(address, Ordering::SeqCst);
    check();
    // SAFETY: no thread is inside the trampoline or will call it again.
    unsafe { hook.remove() }.expect("the hook is removed");
}

/// The trampoline stored in `original`, of a hooked `F`.
fn original<F: Function>(original: &AtomicUsize) -> F::Original {
    // SAFETY: the tests store a trampoline of type `F` before the detour can run.
    unsafe { F::original_at(original.load(Ordering::SeqCst)) }
}

fn lanes(v: V4) -> [f32; 4] {
    // SAFETY: both are 16 bytes of four f32 lanes.
    unsafe { std::mem::transmute::<V4, [f32; 4]>(v) }
}

fn vector(lanes: [f32; 4]) -> V4 {
    // SAFETY: both are 16 bytes of four f32 lanes.
    unsafe { std::mem::transmute::<[f32; 4], V4>(lanes) }
}

static BIG: AtomicUsize = AtomicUsize::new(0);
extern "C" fn big_detour(x: i64) -> Big {
    let mut result = abort_on_unwind(|| original::<BigFn>(&BIG)(x));
    result.v[7] += 1000;
    result
}

#[test]
fn large_struct_return() {
    let target = function::<BigFn>(c"lhc_big");
    let plain = {
        let _code = fixtures::lock();
        (target.function())(3)
    };
    assert_eq!(plain.v, [3, 6, 9, 12, 15, 18, 21, 24]);
    hooked(target, big_detour, &BIG, || {
        let mut expected = plain;
        expected.v[7] += 1000;
        assert_eq!((target.function())(3), expected);
        assert_eq!(original::<BigFn>(&BIG)(3), plain);
    });
    let _code = fixtures::lock();
    assert_eq!((target.function())(3), plain);
}

static MANY: AtomicUsize = AtomicUsize::new(0);
extern "C" fn many_detour(
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
    g: f64,
    h: f64,
    i: f64,
    j: f64,
    k: i64,
) -> f64 {
    abort_on_unwind(|| original::<ManyFn>(&MANY)(a, b, c, d, e, f, g, h, i, j, k)) + 1000.0
}

#[test]
fn stack_arguments() {
    let target = function::<ManyFn>(c"lhc_many");
    let call = |f: ManyFn| f(1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 5);
    {
        let _code = fixtures::lock();
        assert_eq!(call(target.function()), 70.0);
    }
    hooked(target, many_detour, &MANY, || {
        assert_eq!(call(target.function()), 1070.0);
        // SAFETY: the trampoline follows the signature of the target, which never unwinds.
        let plain = unsafe { ManyFn::from_address(MANY.load(Ordering::SeqCst)) };
        assert_eq!(call(plain), 70.0);
    });
}

static VECTOR: AtomicUsize = AtomicUsize::new(0);
extern "C" fn vector_detour(a: V4, b: V4) -> V4 {
    let result = lanes(abort_on_unwind(|| original::<VectorFn>(&VECTOR)(a, b)));
    vector(result.map(|lane| lane + 1000.0))
}

#[test]
fn vector_arguments_and_result() {
    let target = function::<VectorFn>(c"lhc_vector");
    let (a, b) = (vector([1.0, 2.0, 3.0, 4.0]), vector([2.0, 3.0, 4.0, 5.0]));
    {
        let _code = fixtures::lock();
        assert_eq!(lanes((target.function())(a, b)), [3.0, 8.0, 15.0, 24.0]);
    }
    hooked(target, vector_detour, &VECTOR, || {
        assert_eq!(
            lanes((target.function())(a, b)),
            [1003.0, 1008.0, 1015.0, 1024.0]
        );
        assert_eq!(
            lanes(original::<VectorFn>(&VECTOR)(a, b)),
            [3.0, 8.0, 15.0, 24.0]
        );
    });
}

static ALIGNED: AtomicUsize = AtomicUsize::new(0);
extern "C" fn aligned_detour(x: i64) -> i64 {
    abort_on_unwind(|| original::<IntFn>(&ALIGNED)(x)) + 1000
}

#[test]
fn stack_stays_aligned_for_aligned_vector_stores() {
    let target = function::<IntFn>(c"lhc_aligned");
    hooked(target, aligned_detour, &ALIGNED, || {
        assert_eq!((target.function())(21), 1042);
        assert_eq!(original::<IntFn>(&ALIGNED)(21), 42);
    });
}

static CALLER: AtomicUsize = AtomicUsize::new(0);
extern "C" fn caller_detour(x: i64) -> i64 {
    abort_on_unwind(|| original::<IntFn>(&CALLER)(x)) + 1000
}

#[test]
fn compiled_entry_with_landing_pad_and_signed_return_address() {
    let target = function::<IntFn>(c"lhc_caller");
    hooked(target, caller_detour, &CALLER, || {
        assert_eq!((target.function())(21), 1043);
        assert_eq!(original::<IntFn>(&CALLER)(21), 43);
    });
    let _code = fixtures::lock();
    assert_eq!((target.function())(21), 43);
}
