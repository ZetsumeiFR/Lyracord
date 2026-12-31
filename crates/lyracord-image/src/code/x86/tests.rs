//! Instruction bytes with the text a disassembler gives for them. Each one ends with a distance
//! from the next instruction.

use super::{Branch, Stub, Use, scan, stub, usage};

const START: u64 = 0x10_0000;
const DISTANCE: u8 = 0x10;

fn with_distance(opcode: &[u8]) -> Vec<u8> {
    [opcode, &[DISTANCE, 0, 0, 0]].concat()
}

fn found(code: &[u8]) -> Vec<(u64, u64)> {
    let mut found = Vec::new();
    scan(code, START, &mut |source, target| {
        found.push((source, target))
    });
    found
}

#[test]
fn only_a_whole_pointer_in_a_general_register_is_a_load() {
    let cases: &[(&[u8], Use, &str)] = &[
        (&[0x48, 0x8b, 0x05], Use::Load, "mov rax, qword"),
        (&[0x4c, 0x8b, 0x3d], Use::Load, "mov r15, qword"),
        (&[0x48, 0x0f, 0x44, 0x05], Use::Load, "cmove rax, qword"),
        (&[0x4c, 0x0f, 0x47, 0x05], Use::Load, "cmova r8, qword"),
        (&[0x8b, 0x05], Use::Read, "mov eax, dword"),
        (&[0x66, 0x8b, 0x05], Use::Read, "mov ax, word"),
        (&[0x8a, 0x05], Use::Read, "mov al, byte"),
        (&[0x0f, 0xb6, 0x05], Use::Read, "movzx eax, byte"),
        (&[0x48, 0x0f, 0xb6, 0x05], Use::Read, "movzx rax, byte"),
        (&[0x48, 0x0f, 0xb7, 0x05], Use::Read, "movzx rax, word"),
        (&[0x48, 0x0f, 0xbe, 0x05], Use::Read, "movsx rax, byte"),
        (&[0x48, 0x63, 0x05], Use::Read, "movsxd rax, dword"),
        (&[0x0f, 0x44, 0x05], Use::Read, "cmove eax, dword"),
        (&[0xf3, 0x0f, 0x7e, 0x05], Use::Read, "movq xmm0, qword"),
        (
            &[0x66, 0x48, 0x0f, 0x6e, 0x05],
            Use::Read,
            "movq xmm0, qword, second form",
        ),
        (&[0x0f, 0x10, 0x05], Use::Read, "movups xmm0"),
        (&[0xc5, 0xfe, 0x6f, 0x05], Use::Read, "vmovdqu ymm0"),
        (&[0x48, 0x3b, 0x05], Use::Read, "cmp rax, qword"),
        (&[0x48, 0x03, 0x05], Use::Read, "add rax, qword"),
        (&[0x48, 0x0f, 0xaf, 0x05], Use::Read, "imul rax, qword"),
        (
            &[0x48, 0x0f, 0x38, 0xf0, 0x05],
            Use::Read,
            "movbe rax, qword",
        ),
        (&[0xff, 0x35], Use::Read, "push qword"),
        (&[0xff, 0x1d], Use::Read, "call far, 16:32"),
        (&[0x48, 0xff, 0x1d], Use::Read, "call far, 16:64"),
        (&[0xff, 0x2d], Use::Read, "jmp far, 16:32"),
        (&[0x48, 0x87, 0x05], Use::Write, "xchg qword, rax"),
        (&[0x48, 0x89, 0x05], Use::Write, "mov qword, rax"),
        (&[0x48, 0x01, 0x05], Use::Write, "add qword, rax"),
        (&[0x0f, 0x94, 0x05], Use::Write, "sete byte"),
        (&[0x48, 0x8d, 0x05], Use::Address, "lea rax"),
        (&[0xff, 0x15], Use::Through(Branch::Call), "call qword"),
        (&[0xff, 0x25], Use::Through(Branch::Jump), "jmp qword"),
    ];
    for (opcode, expected, text) in cases {
        let code = with_distance(opcode);
        let target = START + code.len() as u64 + u64::from(DISTANCE);
        assert_eq!(found(&code), [(START, target)], "{text}");
        assert_eq!(usage(&code, START), Some(*expected), "{text}");
    }
}

#[test]
fn thread_data_is_not_part_of_the_image() {
    assert_eq!(
        found(&with_distance(&[0x64, 0x48, 0x8b, 0x05])),
        [],
        "mov rax, qword fs:"
    );
    assert_eq!(
        found(&with_distance(&[0x65, 0x48, 0x8b, 0x05])),
        [],
        "mov rax, qword gs:"
    );
    // Only the lower half of the instruction's address counts here.
    let lower = with_distance(&[0x67, 0x48, 0x8b, 0x05]);
    assert_eq!(found(&lower), [], "mov rax, qword [eip]");
}

#[test]
fn a_stub_jumps_through_a_whole_pointer() {
    let near = with_distance(&[0xff, 0x25]);
    let slot = START + near.len() as u64 + u64::from(DISTANCE);
    assert_eq!(stub(&near, START), Some(Stub::Slot(slot)));
    assert_eq!(stub(&with_distance(&[0xff, 0x2d]), START), None, "jmp far");
    assert_eq!(
        stub(&with_distance(&[0x64, 0xff, 0x25]), START),
        None,
        "jmp fs:"
    );
    assert_eq!(
        stub(&with_distance(&[0x65, 0xff, 0x25]), START),
        None,
        "jmp gs:"
    );
    let marked = with_distance(&[0xf3, 0x0f, 0x1e, 0xfa, 0x64, 0xff, 0x25]);
    assert_eq!(stub(&marked, START), None, "endbr64; jmp fs:");
    assert_eq!(
        stub(&with_distance(&[0x67, 0xff, 0x25]), START),
        None,
        "jmp [eip]"
    );
}
