//! Each fact about the client that `lyracord_host::runtime` relies on, and the same program with that one fact
//! changed. `docs/sites/shared.md` lists them with the place in the client that proves each.

use lyracord_image::{Address, Architecture, Image};
use lyracord_locate::{Resolution, SharedId};

use crate::each;
use crate::shared::{all_changed, changed, names_imports, resolved};
use crate::support::{Fixture, Variant};

/// A function, some of its bytes, and others for them.
type Change = (&'static str, &'static [u8], &'static [u8]);
/// The same with an instruction of arm64.
type ChangedWord = (&'static str, u32, u32);

struct Fact {
    name: &'static str,
    of: SharedId,
    on_x86: &'static [Change],
    on_arm64: &'static [ChangedWord],
    reason: &'static str,
}

const OTHER_PLACES: &str = "the client's event loop uses other places of a task";
const OTHER_RUN: &str = "the client's event loop runs its tasks in an unknown way";
const OTHER_DROP: &str = "the client drops its tasks in an unknown way";
const OTHER_QUEUE: &str = "the client's queue looks into a task";
const OTHER_ORDER: &str = "the allocator takes its arguments in another order";
const OTHER_LIST: &str = "a refresh is not added to the list of effects";

/// Room in the program for other instructions, behind the place where the loop has put the task on the stack.
const ROOM: &[u8] = &[0x66, 0x2e, 0x0f, 0x1f, 0x84, 0, 0, 0, 0, 0];
/// The same behind the run.
const LATER: &[u8] = &[0x66, 0x0f, 0x1f, 0x84, 0, 0, 0, 0, 0];
/// The same in the step that drops a task, behind the call that frees it.
const FREED: &[u8] = &[0x0f, 0x1f, 0x40, 0];
/// The same in front of that call.
const FREES: &[u8] = &[0x0f, 0x1f, 0x40, 1];
/// The same on arm64: three behind the place on the stack, two behind the run, and one in the queue. Then three in
/// the step that drops a task, one behind the call that frees it, and one in front.
const HINTS: [u32; 11] = [
    0xd503_261f,
    0xd503_263f,
    0xd503_265f,
    0xd503_267f,
    0xd503_269f,
    0xd503_26bf,
    0xd503_26df,
    0xd503_26ff,
    0xd503_271f,
    0xd503_273f,
    0xd503_275f,
];

const FACTS: [Fact; 28] = [
    Fact {
        name: "the run step uses the fifth method",
        of: SharedId::InterfaceThread,
        on_x86: &[("shared_run", &[0xff, 0x60, 0x20], &[0xff, 0x60, 0x28])],
        on_arm64: &[("shared_run", 0xf940_1101, 0xf940_1501)],
        reason: OTHER_RUN,
    },
    Fact {
        name: "the loop reads where and when the task was made",
        of: SharedId::InterfaceThread,
        on_x86: &[
            (
                "shared_handler",
                &[0x49, 0x8b, 0x56, 0x28],
                &[0x49, 0x8b, 0x56, 0x20],
            ),
            (
                "shared_handler",
                &[0x49, 0x8b, 0x7e, 0x30],
                &[0x49, 0x8b, 0x7e, 0x28],
            ),
            (
                "shared_handler",
                &[0x41, 0x8b, 0x76, 0x38],
                &[0x41, 0x8b, 0x76, 0x30],
            ),
        ],
        on_arm64: &[
            ("shared_handler", 0xa942_8262, 0xa942_0262),
            ("shared_handler", 0xb940_3a61, 0xb940_3261),
        ],
        reason: OTHER_PLACES,
    },
    Fact {
        name: "the loop leaves a task alone once it has run",
        of: SharedId::InterfaceThread,
        on_x86: &[(
            "shared_handler",
            LATER,
            &[0x49, 0x8b, 0x46, 0x28, 0x0f, 0x1f, 0x44, 0, 0],
        )],
        on_arm64: &[("shared_handler", HINTS[3], 0xf940_1668)],
        reason: OTHER_PLACES,
    },
    Fact {
        name: "the loop reads no other place, with the task taken back from the stack",
        of: SharedId::InterfaceThread,
        // mov rax, [rsp + 8]; mov rax, [rax + 0x40]
        on_x86: &[(
            "shared_handler",
            ROOM,
            &[0x48, 0x8b, 0x44, 0x24, 0x08, 0x48, 0x8b, 0x40, 0x40, 0x90],
        )],
        // ldr x8, [sp, #0x20]; ldr x8, [x8, #0x40]
        on_arm64: &[
            ("shared_handler", HINTS[0], 0xf940_13e8),
            ("shared_handler", HINTS[1], 0xf940_2108),
        ],
        reason: OTHER_PLACES,
    },
    Fact {
        name: "the loop reads no other place, with an address that it calculates",
        of: SharedId::InterfaceThread,
        // mov rax, r14; add rax, 0x40; mov rax, [rax]
        on_x86: &[(
            "shared_handler",
            ROOM,
            &[0x4c, 0x89, 0xf0, 0x48, 0x83, 0xc0, 0x40, 0x48, 0x8b, 0x00],
        )],
        // mov x8, x19; add x8, x8, #0x40; ldr x8, [x8]
        on_arm64: &[
            ("shared_handler", HINTS[0], 0xaa13_03e8),
            ("shared_handler", HINTS[1], 0x9101_0108),
            ("shared_handler", HINTS[2], 0xf940_0108),
        ],
        reason: OTHER_PLACES,
    },
    Fact {
        name: "the loop leaves a task alone once it has run, on the stack too",
        of: SharedId::InterfaceThread,
        // mov rax, [rsp + 8]; mov rax, [rax + 0x28]
        on_x86: &[(
            "shared_handler",
            LATER,
            &[0x48, 0x8b, 0x44, 0x24, 0x08, 0x48, 0x8b, 0x40, 0x28],
        )],
        // ldr x8, [sp, #0x20]; ldr x8, [x8, #0x28]
        on_arm64: &[
            ("shared_handler", HINTS[3], 0xf940_13e8),
            ("shared_handler", HINTS[4], 0xf940_1508),
        ],
        reason: OTHER_PLACES,
    },
    Fact {
        name: "the queue does not look into a task that it takes back from the stack",
        of: SharedId::InterfaceThread,
        // mov rax, [rsi + 0x40]
        on_x86: &[(
            "shared_send",
            &[0x0f, 0x1f, 0x44, 0x00, 0x00],
            &[0x48, 0x8b, 0x46, 0x40, 0x90],
        )],
        // ldr x8, [x1, #0x40]
        on_arm64: &[("shared_for_interface", HINTS[5], 0xf940_2028)],
        reason: OTHER_QUEUE,
    },
    Fact {
        name: "nobody looks into a task that the queue gives back",
        of: SharedId::InterfaceThread,
        // mov rcx, [rax + 0x40]
        on_x86: &[(
            "shared_for_interface",
            &[0x0f, 0x1f, 0x44, 0x00, 0x00],
            &[0x48, 0x8b, 0x48, 0x40, 0x90],
        )],
        // There the system's queue gives nothing back.
        on_arm64: &[],
        reason: OTHER_QUEUE,
    },
    Fact {
        name: "the queue keeps the task",
        of: SharedId::InterfaceThread,
        on_x86: &[(
            "shared_send",
            &[0x48, 0x89, 0x77, 0x10],
            &[0x0f, 0x1f, 0x40, 0x00],
        )],
        on_arm64: &[],
        reason: "the client's queue does not keep a task",
    },
    Fact {
        name: "the methods have six entries",
        of: SharedId::InterfaceThread,
        on_x86: &[(
            "shared_drop",
            &[0x48, 0x8b, 0x70, 0x28],
            &[0x48, 0x8b, 0x70, 0x30],
        )],
        on_arm64: &[("shared_drop", 0xf940_1501, 0xf940_1901)],
        reason: OTHER_DROP,
    },
    Fact {
        name: "the number in the methods goes to `cancel` alone",
        of: SharedId::InterfaceThread,
        // mov rsi, [rax + 0x28]
        on_x86: &[("shared_drop", FREES, &[0x48, 0x8b, 0x70, 0x28])],
        // ldr x2, [x8, #0x28]
        on_arm64: &[("shared_drop", HINTS[10], 0xf940_1502)],
        reason: OTHER_DROP,
    },
    Fact {
        name: "the loop keeps the task nowhere",
        of: SharedId::InterfaceThread,
        // mov [rdi], r14
        on_x86: &[(
            "shared_handler",
            ROOM,
            &[0x4c, 0x89, 0x37, 0x0f, 0x1f, 0x80, 0, 0, 0, 0],
        )],
        // str x19, [x1]
        on_arm64: &[("shared_handler", HINTS[0], 0xf900_0033)],
        reason: OTHER_PLACES,
    },
    Fact {
        name: "an address that is lost is not taken for no address",
        of: SharedId::InterfaceThread,
        // mov rax, r14; xor rax, 1; mov rax, [rax]
        on_x86: &[(
            "shared_handler",
            ROOM,
            &[0x4c, 0x89, 0xf0, 0x48, 0x83, 0xf0, 0x01, 0x48, 0x8b, 0x00],
        )],
        // eor x8, x19, #1; ldr x8, [x8]
        on_arm64: &[
            ("shared_handler", HINTS[0], 0xd240_0268),
            ("shared_handler", HINTS[1], 0xf940_0108),
        ],
        reason: "a task in the client's event loop cannot be followed through an address that is \
                 calculated in an unknown way",
    },
    Fact {
        name: "an instruction that is not known can do anything",
        of: SharedId::InterfaceThread,
        // kmovw k0, [rax]
        on_x86: &[(
            "shared_handler",
            ROOM,
            &[0xc5, 0xf8, 0x90, 0x00, 0x66, 0x0f, 0x1f, 0x44, 0, 0],
        )],
        // rdvl x9, #1
        on_arm64: &[("shared_handler", HINTS[0], 0x04bf_5029)],
        reason: OTHER_RUN,
    },
    Fact {
        name: "the loop hands the task to nobody once it has run",
        of: SharedId::InterfaceThread,
        // mov rdi, [rsp + 8]
        on_x86: &[(
            "shared_handler",
            LATER,
            &[0x48, 0x8b, 0x7c, 0x24, 0x08, 0x0f, 0x1f, 0x40, 0],
        )],
        // ldr x0, [sp, #0x20]
        on_arm64: &[("shared_handler", HINTS[3], 0xf940_13e0)],
        reason: OTHER_PLACES,
    },
    Fact {
        name: "the drop step calls no other method",
        of: SharedId::InterfaceThread,
        // mov rax, [rbx]; call [rax + 8]
        on_x86: &[(
            "shared_drop",
            ROOM,
            &[0x48, 0x8b, 0x03, 0xff, 0x50, 0x08, 0x0f, 0x1f, 0x40, 0],
        )],
        // ldr x8, [x19]; ldr x9, [x8, #8]; blr x9
        on_arm64: &[
            ("shared_drop", HINTS[6], 0xf940_0268),
            ("shared_drop", HINTS[7], 0xf940_0509),
            ("shared_drop", HINTS[8], 0xd63f_0120),
        ],
        reason: OTHER_DROP,
    },
    Fact {
        name: "the drop step leaves a task alone once it is freed",
        of: SharedId::InterfaceThread,
        // mov rax, [rbx + 8]
        on_x86: &[("shared_drop", FREED, &[0x48, 0x8b, 0x43, 0x08])],
        // ldr x8, [x19, #8]
        on_arm64: &[("shared_drop", HINTS[9], 0xf940_0668)],
        reason: OTHER_DROP,
    },
    Fact {
        name: "the drop step cancels with the third method and frees with the fourth",
        of: SharedId::InterfaceThread,
        on_x86: &[
            ("shared_drop", &[0xff, 0x50, 0x10], &[0xff, 0x50, 0x18]),
            ("shared_drop", &[0xff, 0x50, 0x18], &[0xff, 0x50, 0x20]),
        ],
        on_arm64: &[
            ("shared_drop", 0xf940_0909, 0xf940_0d09),
            ("shared_drop", 0xf940_0d01, 0xf940_1101),
        ],
        reason: OTHER_DROP,
    },
    Fact {
        name: "the drop step cancels before it frees",
        of: SharedId::InterfaceThread,
        on_x86: &[
            ("shared_drop", &[0xff, 0x50, 0x10], &[0xff, 0x50, 0x18]),
            ("shared_drop", &[0xff, 0x50, 0x18], &[0xff, 0x50, 0x10]),
        ],
        on_arm64: &[
            ("shared_drop", 0xf940_0909, 0xf940_0d09),
            ("shared_drop", 0xf940_0d01, 0xf940_0901),
        ],
        reason: OTHER_DROP,
    },
    Fact {
        name: "the drop step notes it in the second word",
        of: SharedId::InterfaceThread,
        on_x86: &[(
            "shared_drop",
            &[0xf0, 0x48, 0x83, 0x4b, 0x08, 0x08],
            &[0xf0, 0x48, 0x83, 0x4b, 0x20, 0x08],
        )],
        on_arm64: &[("shared_drop", 0xf940_0668, 0xf940_1268)],
        reason: OTHER_DROP,
    },
    Fact {
        name: "the queue does not look into a task",
        of: SharedId::InterfaceThread,
        on_x86: &[(
            "shared_send",
            &[0x48, 0x89, 0x54, 0x24, 0x08],
            &[0x48, 0x8b, 0x42, 0x08, 0x90],
        )],
        on_arm64: &[],
        reason: OTHER_QUEUE,
    },
    Fact {
        name: "the dispatcher has its counts in front",
        of: SharedId::InterfaceThread,
        on_x86: &[(
            "shared_hand_over",
            &[0xf0, 0x48, 0xff, 0x06],
            &[0xf0, 0x48, 0xff, 0x03],
        )],
        on_arm64: &[],
        reason: "the client shares its dispatcher in another way",
    },
    Fact {
        name: "the dispatcher is as large as its table says, behind two counts",
        of: SharedId::InterfaceThread,
        on_x86: &[(
            "shared_platform",
            &[0xbf, 0x60, 0, 0, 0],
            &[0xbf, 0x68, 0, 0, 0],
        )],
        on_arm64: &[],
        reason: "the client shares its dispatcher in another way",
    },
    Fact {
        name: "`post` only hands on what it gets",
        of: SharedId::InterfaceThread,
        on_x86: &[("shared_for_interface", &[0x89, 0xd6], &[0x89, 0xce])],
        on_arm64: &[],
        reason: "`post` takes 4 arguments instead of 3",
    },
    Fact {
        name: "`allocate` gets the size first",
        of: SharedId::Allocator,
        on_x86: &[("shared_allocate", &[0x48, 0x89, 0xfa], &[0x48, 0x89, 0xf2])],
        on_arm64: &[("shared_allocate", 0xaa00_03e2, 0xaa01_03e2)],
        reason: OTHER_ORDER,
    },
    Fact {
        name: "`release` gets the size behind the address",
        of: SharedId::Allocator,
        on_x86: &[("shared_release", &[0x48, 0x89, 0xf1], &[0x48, 0x89, 0xd1])],
        on_arm64: &[("shared_release", 0xaa01_03e3, 0xaa02_03e3)],
        reason: OTHER_ORDER,
    },
    Fact {
        name: "`release` gets the address first",
        of: SharedId::Allocator,
        on_x86: &[("shared_release", &[0x48, 0x89, 0xfe], &[0x48, 0x89, 0xd6])],
        on_arm64: &[("shared_release", 0xaa00_03e1, 0xaa02_03e1)],
        reason: OTHER_ORDER,
    },
    Fact {
        name: "both functions add to one list of the same app",
        of: SharedId::Frame,
        on_x86: &[(
            "shared_refresh",
            &[0x48, 0x8d, 0xbf, 0x20, 0x01],
            &[0x48, 0x8d, 0xbf, 0x28, 0x01],
        )],
        on_arm64: &[("shared_refresh", 0x9104_8000, 0x9104_a000)],
        reason: OTHER_LIST,
    },
];

/// Where these bytes are in a function. They are there once.
fn place(fixture: &Fixture, image: &Image, function: &str, bytes: &[u8]) -> Address {
    let function = image
        .function_at(fixture.address(function))
        .expect("a function");
    let length = usize::try_from(function.end.0 - function.start.0).unwrap();
    let code = image.bytes(function.start, length).unwrap();
    let places: Vec<_> = (0..length)
        .filter(|at| code[*at..].starts_with(bytes))
        .collect();
    let [place] = places[..] else {
        panic!("{bytes:x?} is there {} times", places.len());
    };
    Address(function.start.0 + place as u64)
}

fn assert_incompatible(image: &Image, of: SharedId, reason: &str, name: &str) {
    let site = resolved(image, of);
    let reason = reason.to_owned();
    assert_eq!(
        site.resolution(),
        &Resolution::Incompatible { reason },
        "{name}"
    );
}

fn with(
    fixture: &Fixture,
    image: &Image,
    on_x86: &[Change],
    on_arm64: &[ChangedWord],
) -> Option<Image> {
    let changes: Vec<_> = match image.architecture() {
        Architecture::X86_64 => on_x86
            .iter()
            .map(|(function, from, to)| (place(fixture, image, function, from), to.to_vec()))
            .collect(),
        Architecture::Arm64 => on_arm64
            .iter()
            .map(|(function, from, to)| {
                let from = place(fixture, image, function, &from.to_le_bytes());
                (from, to.to_le_bytes().to_vec())
            })
            .collect(),
    };
    (!changes.is_empty()).then(|| all_changed(fixture, image, &changes))
}

#[test]
fn a_changed_fact_makes_the_anchor_incompatible() {
    each(|variant, fixture, image| {
        if !names_imports(variant) {
            return;
        }
        // Each is a program of its own, which takes a moment to read.
        std::thread::scope(|scope| {
            for facts in FACTS.chunks(FACTS.len().div_ceil(6)) {
                scope.spawn(move || {
                    for fact in facts {
                        if let Some(other) = with(fixture, image, fact.on_x86, fact.on_arm64) {
                            assert_incompatible(&other, fact.of, fact.reason, fact.name);
                        }
                    }
                });
            }
        });
    });
}

/// A call has its target by the distance to it, so it is made here.
#[test]
fn a_loop_that_shows_a_task_to_another_function_is_incompatible() {
    each(|variant, fixture, image| {
        if !names_imports(variant) {
            return;
        }
        let shown = fixture.address("shared_noted").0;
        let change = match image.architecture() {
            Architecture::X86_64 => {
                let room = place(fixture, image, "shared_handler", ROOM);
                let distance = shown.wrapping_sub(room.0 + 8) as u32;
                // mov rdi, r14; call
                let call = [
                    &[0x4c, 0x89, 0xf7, 0xe8],
                    &distance.to_le_bytes()[..],
                    &[0x66, 0x90],
                ];
                (room, call.concat())
            }
            Architecture::Arm64 => {
                let room = place(fixture, image, "shared_handler", &HINTS[0].to_le_bytes());
                let distance = shown.wrapping_sub(room.0 + 4) as u32 >> 2 & 0x03ff_ffff;
                // mov x0, x19; bl
                let words = [0xaa13_03e0, 0x9400_0000 | distance];
                (room, words.map(u32::to_le_bytes).concat())
            }
        };
        let other = all_changed(fixture, image, &[change]);
        assert_incompatible(&other, SharedId::InterfaceThread, OTHER_PLACES, "shown");
    });
}

/// The program with a call in a room that is there for it. What the registers hold there is given.
fn with_call(
    fixture: &Fixture,
    image: &Image,
    (function, hint): (&str, u32),
    target: &str,
) -> Image {
    let target = fixture.address(target).0;
    let (room, call) = match image.architecture() {
        Architecture::X86_64 => {
            let room = place(fixture, image, function, ROOM);
            let distance = target.wrapping_sub(room.0 + 5) as u32;
            let nothing = [0x0f, 0x1f, 0x44, 0, 0];
            (
                room,
                [&[0xe8], &distance.to_le_bytes()[..], &nothing].concat(),
            )
        }
        Architecture::Arm64 => {
            let room = place(fixture, image, function, &hint.to_le_bytes());
            let distance = target.wrapping_sub(room.0) as u32 >> 2 & 0x03ff_ffff;
            (room, (0x9400_0000 | distance).to_le_bytes().to_vec())
        }
    };
    all_changed(fixture, image, &[(room, call)])
}

/// The step gets the place of the task, so whoever gets that place can look into the task.
#[test]
fn a_drop_step_that_shows_the_place_of_a_task_is_incompatible() {
    each(|variant, fixture, image| {
        if !names_imports(variant) {
            return;
        }
        let room = ("shared_drop", HINTS[6]);
        let other = with_call(fixture, image, room, "trace_looks");
        assert_incompatible(&other, SharedId::InterfaceThread, OTHER_DROP, "looks");
        // One that reads beside the task's address is followed and does no harm.
        let other = with_call(fixture, image, room, "trace_reads_more");
        let site = resolved(&other, SharedId::InterfaceThread);
        assert!(matches!(site.resolution(), Resolution::Ready), "{site:?}");
    });
}

/// On Linux the loop gets a closure with the task in it. On macOS it gets the task itself.
#[test]
fn a_loop_that_shows_its_closure_is_incompatible() {
    each(|variant, fixture, image| {
        if !names_imports(variant) || image.architecture() == Architecture::Arm64 {
            return;
        }
        let other = with_call(
            fixture,
            image,
            ("shared_handler", HINTS[0]),
            "trace_looks_beside",
        );
        let reason = "a task in the client's event loop cannot be followed through a call that \
                      gets what leads to it";
        assert_incompatible(&other, SharedId::InterfaceThread, reason, "closure");
    });
}

/// Without the call the loop does something else with a task, whatever that is.
#[test]
fn a_loop_without_the_run_step_is_incompatible() {
    each(|variant, fixture, image| {
        if !names_imports(variant) {
            return;
        }
        let run = fixture.address("shared_run");
        let calls = image.calls_from(fixture.address("shared_handler"));
        let call = calls.iter().find(|call| call.target == Some(run));
        let call = call.expect("the step is called").source;
        let nothing: &[u8] = match image.architecture() {
            Architecture::X86_64 => &[0x0f, 0x1f, 0x44, 0, 0],
            Architecture::Arm64 => &[0x1f, 0x20, 0x03, 0xd5],
        };
        let other = changed(fixture, image, call, nothing);
        assert_incompatible(&other, SharedId::InterfaceThread, OTHER_RUN, "the run step");
    });
}

/// With a larger alignment the dispatcher does not follow its counts directly.
#[test]
fn a_dispatcher_with_a_gap_in_front_is_incompatible() {
    each(|variant, fixture, image| {
        if !names_imports(variant) {
            return;
        }
        let alignment = Address(fixture.address("SHARED_METHODS").0 + 16);
        for other in [0_u64, 32, 64] {
            let other = changed(fixture, image, alignment, &other.to_le_bytes());
            let reason = "the client's dispatcher is aligned in another way";
            assert_incompatible(&other, SharedId::InterfaceThread, reason, "alignment");
        }
    });
}

#[test]
fn a_queue_that_refuses_the_urgency_of_lyracord_is_incompatible() {
    each(|_, fixture, image| {
        if image.architecture() == Architecture::Arm64 {
            // There the system's queue has none.
            return;
        }
        let refused = image.bytes(fixture.address("SHARED_URGENCIES"), 4).unwrap();
        let other = changed(fixture, image, fixture.address("SHARED_NORMAL"), refused);
        let reason = "the client's queue has other urgencies";
        assert_incompatible(&other, SharedId::InterfaceThread, reason, "urgency");
    });
}

/// A hook would lose an argument that it does not know, and a call would leave it out.
#[test]
fn a_function_with_another_argument_is_incompatible() {
    each(|variant, fixture, image| {
        if !names_imports(variant) {
            return;
        }
        // Another register is asked for: the last one that holds an argument.
        let (from, to, last): (&[u8], &[u8], _) = match image.architecture() {
            Architecture::X86_64 => (&[0x48, 0x85, 0xff], &[0x4d, 0x85, 0xc9], 6),
            Architecture::Arm64 => (&[0x1f, 0, 0, 0xf1], &[0xff, 0, 0, 0xf1], 8),
        };
        // The same with a fraction, and on arm64 with the address for a large result.
        let others: &[&[u8]] = match image.architecture() {
            // movmskps eax, xmm0
            Architecture::X86_64 => &[&[0x0f, 0x50, 0xc0]],
            // fcmp d0, #0.0; cmp x8, #0
            Architecture::Arm64 => &[&[0x08, 0x20, 0x60, 0x1e], &[0x1f, 0x01, 0, 0xf1]],
        };
        for (of, name, function, count) in [
            (SharedId::Allocator, "allocate", "shared_allocate", 2),
            (SharedId::Allocator, "release", "shared_release", 3),
            (SharedId::InterfaceThread, "post", "shared_for_interface", 3),
            (
                SharedId::InterfaceThread,
                "hand-over",
                "shared_hand_over",
                3,
            ),
            (SharedId::Frame, "queue-effect", "shared_queue", 2),
            (SharedId::Frame, "refresh-windows", "shared_refresh", 1),
        ] {
            let is_used = of != SharedId::InterfaceThread || matches!(variant, Variant::ElfRela);
            if is_used {
                let place = place(fixture, image, function, from);
                let other = changed(fixture, image, place, to);
                let reason = format!("`{name}` takes {last} arguments instead of {count}");
                assert_incompatible(&other, of, &reason, name);
                for to in others {
                    let other = changed(fixture, image, place, to);
                    let reason = format!("`{name}` takes arguments of another kind");
                    assert_incompatible(&other, of, &reason, name);
                }
            }
        }
    });
}
