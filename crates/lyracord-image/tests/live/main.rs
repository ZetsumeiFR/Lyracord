//! The reader on this test program itself: in memory and from its file.

#![allow(unsafe_code)]
#![cfg(any(
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]

mod variables;

use std::arch::{asm, global_asm};
use std::hint::black_box;
use std::sync::atomic::AtomicU64;

use lyracord_image::{Address, Image, Index, MemoryAddress, PointerCoverage, ReferenceKind};
use variables::constant_pointers;

#[inline(never)]
fn live_callee(value: u64) -> u64 {
    black_box(value).wrapping_mul(0x5151)
}

#[inline(never)]
fn live_caller(value: u64) -> u64 {
    live_callee(value).wrapping_add(1)
}

static LIVE_TEXT: [u8; 22] = *b"lyracord live text one";
static LIVE_POINTER: &[u8; 22] = &LIVE_TEXT;
static LIVE_TABLE: [fn(u64) -> u64; 2] = [live_callee, live_caller];

/// Has no bytes in the file, but a pointer to it has.
static LIVE_ZEROED: AtomicU64 = AtomicU64::new(0);
static LIVE_ZEROED_POINTER: &AtomicU64 = &LIVE_ZEROED;

#[unsafe(no_mangle)]
static LIVE_TAG_TARGET: [u8; 8] = *b"tag here";

// A pointer with a tag in its top byte, which Rust cannot write as a constant.
#[cfg(target_os = "macos")]
global_asm!(
    ".section __DATA,__const",
    ".globl _LIVE_TAGGED",
    ".p2align 3",
    "_LIVE_TAGGED:",
    ".quad _LIVE_TAG_TARGET + 0x8000000000000000",
    ".text"
);
#[cfg(target_os = "linux")]
global_asm!(
    ".pushsection .data.rel.ro,\"aw\",@progbits",
    ".globl LIVE_TAGGED",
    ".p2align 3",
    "LIVE_TAGGED:",
    ".quad LIVE_TAG_TARGET + 0x8000000000000000",
    ".popsection"
);
unsafe extern "C" {
    static LIVE_TAGGED: u64;
}

/// Reads the lowest byte of a pointer, never the text it points to.
#[inline(never)]
fn reads_one_byte_of_a_pointer() -> u32 {
    let byte: u32;
    // SAFETY: reads a valid static.
    unsafe {
        #[cfg(target_arch = "x86_64")]
        asm!("movzx {byte:e}, byte ptr [rip + {slot}]", byte = out(reg) byte, slot = sym LIVE_POINTER);
        #[cfg(target_arch = "aarch64")]
        asm!(
            "adrp {byte:x}, {slot}@PAGE",
            "ldrb {byte:w}, [{byte:x}, {slot}@PAGEOFF]",
            byte = out(reg) byte,
            slot = sym LIVE_POINTER,
        );
    }
    byte
}

#[inline(never)]
fn reads_a_whole_pointer() -> u64 {
    let pointer: u64;
    // SAFETY: reads a valid static.
    unsafe {
        #[cfg(target_arch = "x86_64")]
        asm!("mov {pointer}, qword ptr [rip + {slot}]", pointer = out(reg) pointer, slot = sym LIVE_POINTER);
        #[cfg(target_arch = "aarch64")]
        asm!(
            "adrp {pointer}, {slot}@PAGE",
            "ldr {pointer}, [{pointer}, {slot}@PAGEOFF]",
            pointer = out(reg) pointer,
            slot = sym LIVE_POINTER,
        );
    }
    pointer
}

fn both() -> (Image, Image) {
    let path = std::env::current_exe().expect("this program has a file");
    let file = Image::open(&path).expect("this program is a valid image");
    // SAFETY: nothing changes this program's code or constants while the test runs.
    let live = unsafe { Image::current_process() }.expect("this program is in memory");
    (file, live)
}

fn memory<T: ?Sized>(value: *const T) -> MemoryAddress {
    MemoryAddress(value.cast::<u8>() as u64)
}

#[test]
fn memory_and_file_give_the_same_answers() {
    let (file, live) = both();
    let text = live
        .address_of_memory(memory(&raw const LIVE_TEXT))
        .expect("inside the image");
    assert_eq!(
        live.memory_address(text),
        Some(memory(&raw const LIVE_TEXT))
    );
    assert!(live.find("lyracord live text one").contains(&text));
    assert_eq!(
        file.find("lyracord live text one"),
        live.find("lyracord live text one")
    );
    assert_eq!(live.file_offset(text), file.file_offset(text));

    let pointer = live
        .address_of_memory(memory(&raw const *black_box(&LIVE_POINTER)))
        .unwrap();
    assert_eq!(live.pointer_at(pointer), Some(text));
    assert_eq!(file.pointer_at(pointer), Some(text));
    assert_eq!(live.pointer_slots(text), file.pointer_slots(text));

    let table = live
        .address_of_memory(memory(black_box(&raw const LIVE_TABLE)))
        .unwrap();
    let caller = live
        .address_of_memory(memory(live_caller as fn(u64) -> u64 as *const u8))
        .unwrap();
    assert_eq!(
        live.pointer_at(lyracord_image::Address(table.0 + 8)),
        Some(caller)
    );
    assert_eq!(live.function_at(caller), file.function_at(caller));
    assert_eq!(
        live.function_at(caller).map(|function| function.start),
        Some(caller)
    );
    black_box(live_caller(1));
}

#[test]
fn memory_and_file_give_the_same_index() {
    let (file, live) = both();
    let (from_file, from_memory) = (Index::new(&file), Index::new(&live));
    assert_eq!(from_file.reference_count(), from_memory.reference_count());
    let callee = live
        .address_of_memory(memory(live_callee as fn(u64) -> u64 as *const u8))
        .unwrap();
    let caller = live
        .address_of_memory(memory(live_caller as fn(u64) -> u64 as *const u8))
        .unwrap();
    let calls = from_memory.calls_to(callee);
    assert_eq!(calls, from_file.calls_to(callee));
    assert!(calls.iter().any(|call| {
        call.kind == ReferenceKind::Call
            && live
                .function_at(call.source)
                .is_some_and(|function| function.start == caller)
    }));
    let (line, column) = (line!() + 1, 20);
    let location = panic_here();
    // Keeps the record in an optimized program, where it would otherwise be computed away.
    black_box(location);
    assert_eq!(location.column(), column);
    let found = live.panic_locations(location.file(), column);
    assert!(found.iter().any(|found| found.line == line));
    assert_eq!(found, file.panic_locations(location.file(), column));
}

#[track_caller]
fn panic_here() -> &'static std::panic::Location<'static> {
    std::panic::Location::caller()
}

/// Every pointer in constant data, not only those the test knows.
#[test]
fn memory_and_file_hold_the_same_constant_pointers() {
    let (file, live) = both();
    assert!(live.build_id().is_some());
    assert_eq!(live.build_id(), file.build_id());
    assert_eq!(live.pointer_coverage(), PointerCoverage::Complete);
    assert_eq!(file.pointer_coverage(), PointerCoverage::Complete);
    let declared = constant_pointers(&file);
    assert!(declared.len() > 100, "only {} pointers", declared.len());
    assert_eq!(declared, constant_pointers(&live));
    for (slot, target) in declared {
        assert_eq!(live.pointer_at(slot), Some(target));
        assert_eq!(file.pointer_at(slot), Some(target));
    }
}

#[test]
fn a_partial_read_of_a_slot_is_no_reference_to_what_it_points_to() {
    black_box((reads_one_byte_of_a_pointer(), reads_a_whole_pointer()));
    let (file, live) = both();
    let at = |value: MemoryAddress| live.address_of_memory(value).expect("inside the image");
    let (text, slot) = (
        at(memory(&raw const LIVE_TEXT)),
        at(memory(&raw const LIVE_POINTER)),
    );
    let partial = at(memory(
        reads_one_byte_of_a_pointer as fn() -> u32 as *const u8,
    ));
    let whole = at(memory(reads_a_whole_pointer as fn() -> u64 as *const u8));
    for image in [&file, &live] {
        let index = Index::new(image);
        let users = |target: Address, kind: ReferenceKind| -> Vec<Address> {
            index
                .references_to(target)
                .into_iter()
                .filter(|reference| reference.kind == kind)
                .filter_map(|reference| Some(image.function_at(reference.source)?.start))
                .collect()
        };
        let readers = users(slot, ReferenceKind::Read);
        assert!(
            readers.contains(&partial) && readers.contains(&whole),
            "both read the slot"
        );
        let named = users(text, ReferenceKind::Address);
        assert!(named.contains(&whole), "the whole pointer names the text");
        assert!(
            !named.contains(&partial),
            "one byte of the pointer does not"
        );
    }
}

#[test]
fn tagged_and_zero_filled_data_give_the_same_slots() {
    let (file, live) = both();
    let at = |value: MemoryAddress| live.address_of_memory(value).expect("inside the image");
    let cases = [
        (
            at(memory(black_box(&raw const LIVE_TAGGED))),
            at(memory(&raw const LIVE_TAG_TARGET)),
            "tagged",
        ),
        (
            at(memory(black_box(&raw const LIVE_ZEROED_POINTER))),
            at(memory(&raw const LIVE_ZEROED)),
            "to zero-filled memory",
        ),
    ];
    for (image, name) in [(&file, "file"), (&live, "memory")] {
        for (slot, target, what) in cases {
            assert_eq!(image.pointer_at(slot), Some(target), "{name}: {what}");
            assert!(
                image.pointer_slots(target).contains(&slot),
                "{name}: {what}, by target"
            );
            assert!(
                image.pointers().any(|found| found == (slot, target)),
                "{name}: {what}, listed"
            );
        }
        assert_eq!(image.bytes(cases[1].1, 8), None);
    }
}

/// Another process may write into a program file while it is examined.
#[test]
fn an_open_image_does_not_change_with_its_file() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("program");
    std::fs::copy(std::env::current_exe().unwrap(), &path).unwrap();
    let image = Image::open(&path).unwrap();
    let text = image.find(LIVE_TEXT)[0];
    let offset = image.file_offset(text).unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    std::os::unix::fs::FileExt::write_all_at(&file, b"changed", offset.0).unwrap();
    assert_eq!(image.bytes(text, LIVE_TEXT.len()), Some(&LIVE_TEXT[..]));
}

/// Starts a copy of this program that runs one test below, which then changes its own file.
fn run_copy(test: &str) {
    let folder = tempfile::tempdir().unwrap();
    let program = folder.path().join("program");
    std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    // The harness names a test without the crate.
    let test = match module_path!().split_once("::") {
        Some((_, module)) => format!("{module}::{test}"),
        None => test.to_owned(),
    };
    let output = std::process::Command::new(&program)
        .args([test.as_str(), "--exact", "--ignored", "--nocapture"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(text.contains("1 passed"), "{text}");
}

#[test]
fn says_when_slots_can_be_missing() {
    run_copy("copy_without_its_file");
    run_copy("copy_with_another_file");
}

#[test]
#[ignore = "started by says_when_slots_can_be_missing"]
fn copy_without_its_file() {
    let file = Image::open(std::env::current_exe().unwrap()).unwrap();
    std::fs::remove_file(std::env::current_exe().unwrap()).unwrap();
    check_changed_copy(&file);
}

/// What an update does: a file with other content and the same name.
#[test]
#[ignore = "started by says_when_slots_can_be_missing"]
fn copy_with_another_file() {
    let path = std::env::current_exe().unwrap();
    let file = Image::open(&path).unwrap();
    let mut other = std::fs::read(&path).unwrap();
    let id = file.build_id().unwrap();
    let start = other
        .windows(id.len())
        .position(|bytes| bytes == id)
        .unwrap();
    other[start] ^= 1;
    std::fs::write(path.with_extension("new"), other).unwrap();
    std::fs::rename(path.with_extension("new"), &path).unwrap();
    check_changed_copy(&file);
}

fn check_changed_copy(file: &Image) {
    // SAFETY: nothing changes this program's code or constants while the test runs.
    let live = unsafe { Image::current_process() }.unwrap();
    // Only chained fixups need the file, because the loader writes over them.
    let chained = module_path!().contains("chained_fixups");
    let expected = if cfg!(target_os = "macos") && chained {
        PointerCoverage::AlignedOnly
    } else {
        PointerCoverage::Complete
    };
    assert_eq!(live.pointer_coverage(), expected);
    assert_eq!(live.build_id(), file.build_id(), "of the program in memory");
    let text = live
        .address_of_memory(memory(&raw const LIVE_TEXT))
        .unwrap();
    assert!(!live.pointer_slots(text).is_empty());
    assert_eq!(live.pointer_slots(text), file.pointer_slots(text));
}
