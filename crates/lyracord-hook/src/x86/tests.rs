//! Relocation of x86_64 entries at chosen addresses, checked by decoding the trampoline. Runs on
//! every host; the fixtures run the same forms for real on x86_64.

use iced_x86::{Code, Decoder, DecoderOptions, Instruction};

use super::{SLOT, TRAMPOLINE, build, jump, prepare};
use crate::HookError;
use crate::plan::Placement;

const PC: u64 = 0x5555_0000_1000;
const PAGE: u64 = PC + 0x7000_0000;
const PAGE_LEN: u64 = 0x1000;

/// Builds a hook for `code` at `PC` with its page at `PAGE`; returns the decoded trampoline, the
/// page and the patch.
fn trampoline(code: &[u8]) -> (Vec<Instruction>, Vec<u8>, Vec<u8>) {
    let entry = prepare(code, PC, PAGE_LEN).expect("the entry can be hooked");
    let built = build(
        &entry,
        Placement {
            pc: PC,
            page: PAGE,
            detour: 0x1234_5678,
        },
    )
    .expect("it builds");
    let start = PAGE + TRAMPOLINE as u64;
    let mut decoder = Decoder::with_ip(
        64,
        &built.bytes[TRAMPOLINE..SLOT],
        start,
        DecoderOptions::NONE,
    );
    let mut instructions = Vec::new();
    for instruction in &mut decoder {
        let jump_back =
            instruction.code() == Code::Jmp_rel32_64 && instruction.near_branch_target() >= PC;
        instructions.push(instruction);
        if jump_back && instruction.near_branch_target() < PC + code.len() as u64 {
            break;
        }
    }
    (instructions, built.bytes, built.patch)
}

#[test]
fn short_conditional_branch_becomes_near_and_keeps_its_target() {
    // test rdi, rdi; jz +0x10; then the function continues.
    let code = [
        0x48, 0x85, 0xff, 0x74, 0x10, 0x90, 0xc3, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
        0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0xc3,
    ];
    let (instructions, _, patch) = trampoline(&code);
    assert_eq!(instructions[1].code(), Code::Je_rel32_64);
    assert_eq!(instructions[1].near_branch_target(), PC + 5 + 0x10);
    assert_eq!(
        instructions[2].near_branch_target(),
        PC + 5,
        "back to the first byte not moved"
    );
    let relay = i64::from(i32::from_le_bytes(patch[1..5].try_into().expect("rel32")));
    assert_eq!(
        PC.wrapping_add_signed(5 + relay),
        PAGE,
        "the entry jumps to the relay"
    );
}

#[test]
fn rip_relative_operand_keeps_its_absolute_address() {
    // lea rax, [rip + 0x100]; ret
    let code = [0x48, 0x8d, 0x05, 0x00, 0x01, 0x00, 0x00, 0xc3];
    let (instructions, _, _) = trampoline(&code);
    assert!(instructions[0].is_ip_rel_memory_operand());
    assert_eq!(instructions[0].ip_rel_memory_address(), PC + 7 + 0x100);
}

#[test]
fn call_pushes_the_original_return_address_and_jumps() {
    // call +0x20; ret
    let code = [0xe8, 0x20, 0x00, 0x00, 0x00, 0xc3];
    let (instructions, page, _) = trampoline(&code);
    assert_eq!(instructions[0].code(), Code::Push_rm64);
    assert_eq!(instructions[0].ip_rel_memory_address(), PAGE + SLOT as u64);
    assert_eq!(
        u64::from_le_bytes(page[SLOT..SLOT + 8].try_into().expect("slot")),
        PC + 5
    );
    assert_eq!(instructions[1].code(), Code::Jmp_rel32_64);
    assert_eq!(instructions[1].near_branch_target(), PC + 5 + 0x20);
}

#[test]
fn indirect_call_through_the_stack_pointer_is_refused() {
    // Each call is the last moved instruction, so only its use of the stack pointer is wrong.
    let cases: [(&str, &[u8], usize); 3] = [
        (
            "xchg ax, ax; call [rsp + 8]",
            &[0x66, 0x90, 0xff, 0x54, 0x24, 0x08, 0xc3],
            2,
        ),
        ("call [esp + 4]", &[0x67, 0xff, 0x54, 0x24, 0x04, 0xc3], 0),
        (
            "lea rax, [rdi + 7]; call rsp",
            &[0x48, 0x8d, 0x47, 0x07, 0xff, 0xd4, 0xc3],
            4,
        ),
    ];
    for (name, code, offset) in cases {
        let reason = "the call finds its target through the stack pointer";
        assert_eq!(
            prepare(code, PC, PAGE_LEN).err(),
            Some(HookError::Unmovable { offset, reason }),
            "{name}"
        );
    }
}

#[test]
fn branches_are_refused_up_to_the_last_replaced_byte_and_no_further() {
    // lea rax, [rdi + 7]; nop; jmp to the offset under test; the same behind endbr64.
    let plain = [0x48, 0x8d, 0x47, 0x07, 0x90, 0xeb, 0x00];
    let landing = [
        0xf3, 0x0f, 0x1e, 0xfa, 0x48, 0x8d, 0x47, 0x07, 0x90, 0xeb, 0x00,
    ];
    for (code, replaced) in [(&plain[..], 5_u8), (&landing[..], 9)] {
        let end = u8::try_from(code.len()).expect("a short function");
        let jump_to = |to: u8| {
            let mut code = code.to_vec();
            *code.last_mut().expect("the displacement") = to.wrapping_sub(end);
            prepare(&code, PC, PAGE_LEN).err()
        };
        for to in 0..replaced {
            let (from, to) = (code.len() - 2, usize::from(to));
            assert_eq!(
                jump_to(u8::try_from(to).expect("small")),
                Some(HookError::BranchIntoPatch { from, to })
            );
        }
        assert_eq!(jump_to(replaced), None, "the first byte that stays");
    }
}

#[test]
fn jump_reaches_exactly_the_limits_of_its_displacement() {
    let from = PC;
    let next = from + 5;
    let (low, high) = (i64::from(i32::MIN), i64::from(i32::MAX));
    for distance in [low, low + 1, -1, 0, high - 1, high] {
        let bytes = jump(from, next.wrapping_add_signed(distance)).expect("in reach");
        let mut decoder = Decoder::with_ip(64, &bytes, from, DecoderOptions::NONE);
        assert_eq!(
            decoder.decode().near_branch_target(),
            next.wrapping_add_signed(distance)
        );
    }
    for distance in [low - 1, high + 1] {
        assert_eq!(
            jump(from, next.wrapping_add_signed(distance)),
            Err(HookError::NoNearMemory)
        );
    }
}

#[test]
fn both_ends_of_the_window_are_in_reach_of_every_moved_reference() {
    // lea rax, [rip - 0x7ffffff0], then the same with the largest positive displacement.
    for displacement in [-0x7fff_fff0_i32, 0x7fff_fff0] {
        let mut code = vec![0x48, 0x8d, 0x05];
        code.extend(displacement.to_le_bytes());
        code.push(0xc3);
        let target = (PC + 7).wrapping_add_signed(i64::from(displacement));
        let entry = prepare(&code, PC, PAGE_LEN).expect("the entry can be hooked");
        for page in [entry.window.lo, entry.window.hi] {
            let at = Placement {
                pc: PC,
                page,
                detour: 1,
            };
            let built = build(&entry, at).expect("the ends of the window are in reach");
            let start = page + TRAMPOLINE as u64;
            let mut decoder =
                Decoder::with_ip(64, &built.bytes[TRAMPOLINE..], start, DecoderOptions::NONE);
            assert_eq!(decoder.decode().ip_rel_memory_address(), target);
        }
    }
}

#[test]
fn relay_jumps_to_the_detour() {
    let (_, page, _) = trampoline(&[0x48, 0x8d, 0x47, 0x07, 0x90, 0xc3]);
    assert_eq!(page[..6], [0xff, 0x25, 0, 0, 0, 0]);
    assert_eq!(
        u64::from_le_bytes(page[6..14].try_into().expect("address")),
        0x1234_5678
    );
}
