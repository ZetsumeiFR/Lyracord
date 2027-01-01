//! [`Flow`] of an instruction for x86_64, mostly from the tables of the decoder.

use iced_x86::{
    Instruction as Decoded, InstructionInfo, Mnemonic, OpAccess, OpKind, Register as Name,
};

use super::STACK;
use crate::code::Register;
use crate::code::flow::{Base, Flow, Meaning, Registers, Touch, VECTORS};

fn is_read(access: OpAccess) -> bool {
    match access {
        // What is written only under a condition keeps its old content otherwise.
        OpAccess::CondWrite => true,
        OpAccess::None | OpAccess::Write | OpAccess::NoMemAccess => false,
        OpAccess::Read | OpAccess::CondRead | OpAccess::ReadWrite | OpAccess::ReadCondWrite => true,
    }
}

pub(super) fn flow(decoded: &Decoded, info: &InstructionInfo) -> Option<Flow> {
    if decoded.is_invalid() {
        return None;
    }
    let mut flow = Flow::NOTHING;
    for used in info.used_registers() {
        let name = used.register();
        if name.is_segment_register() || name.is_ip() {
            continue;
        }
        let register = Some(register(name)?);
        if is_read(used.access()) {
            flow.read = flow.read.with(register);
        }
        if super::is_change(used.access()) {
            flow.written = flow.written.with(register);
            if name.is_gpr8() || name.is_gpr16() {
                flow.partly = flow.partly.with(register);
            }
        }
    }
    let is_call = decoded.is_call_near() || decoded.is_call_near_indirect();
    if is_call {
        // The function that is called takes the address to return to off the stack again.
        flow.written = Registers::default();
    }
    let mut touches = Vec::new();
    for used in info.used_memory() {
        let access = used.access();
        let is_operand =
            used.base() != Name::RSP || used.displacement() == decoded.memory_displacement64();
        // The address to return to is the business of the function that is called.
        if access == OpAccess::NoMemAccess || is_call && !(is_operand && is_read(access)) {
            continue;
        }
        let base = match (used.segment(), used.base()) {
            (Name::FS | Name::GS, _) => Base::Thread,
            (_, Name::None) if used.index() == Name::None => Base::Fixed(used.displacement()),
            // Only an index, or a base of half a register: the address is made from what is read.
            (_, Name::None) => Base::Register(register(used.index())?),
            (_, base) => Base::Register(register(base)?),
        };
        // Without a size it is one of those that save a whole state, or a repeated one.
        let is_constant = used.memory_size().size() != 0
            && used.index() == Name::None
            && (used.base() == Name::None || used.base().is_gpr64())
            && !decoded.is_string_instruction();
        touches.push(Touch {
            base,
            index: register(used.index()),
            distance: match base {
                Base::Fixed(_) => Some(0),
                Base::Register(_) | Base::Thread => is_constant.then_some(used.displacement()),
            },
            size: u32::try_from(used.memory_size().size()).ok()?,
            is_read: is_read(access),
            is_written: super::is_change(access),
        });
    }
    let [first, second] = match touches[..] {
        [] => [None; 2],
        [one] => [Some(one), None],
        [one, two] => [Some(one), Some(two)],
        _ => return None,
    };
    flow.touches = [first, second];
    // Registers that the operands name directly. What is used without being named, as by CMPXCHG, counts too.
    let of_addresses = [decoded.memory_base(), decoded.memory_index(), Name::RSP];
    let only_address = |one: Register| {
        let is_named = (0..decoded.op_count()).any(|at| {
            decoded.op_kind(at) == OpKind::Register
                && register(decoded.op_register(at)) == Some(one)
                // What is only written there is not what was read.
                && is_read(info.op_access(at))
        });
        !is_named && of_addresses.iter().any(|name| register(*name) == Some(one))
    };
    for one in flow.read.iter() {
        if touches.is_empty() || !only_address(one) {
            flow.data = flow.data.with(Some(one));
        }
    }
    if is_all_ones(decoded) {
        flow.read = Registers::default();
        flow.data = Registers::default();
    }
    flow.meaning = meaning(decoded);
    let pushed = decoded.stack_pointer_increment();
    if pushed != 0 && !is_call {
        flow.moved = Some((Register(STACK), i64::from(pushed).cast_unsigned()));
    }
    Some(flow)
}

/// Whether a vector is compared with itself, which sets all bits, whatever it held.
fn is_all_ones(decoded: &Decoded) -> bool {
    let (one, other) = match decoded.op_count() {
        2 => (decoded.op0_register(), decoded.op1_register()),
        _ => (decoded.op1_register(), decoded.op2_register()),
    };
    let compares = matches!(
        decoded.mnemonic(),
        Mnemonic::Pcmpeqb
            | Mnemonic::Pcmpeqw
            | Mnemonic::Pcmpeqd
            | Mnemonic::Pcmpeqq
            | Mnemonic::Vpcmpeqb
            | Mnemonic::Vpcmpeqw
            | Mnemonic::Vpcmpeqd
            | Mnemonic::Vpcmpeqq
    );
    compares && one == other && one != Name::None
}

/// A general register or a vector. `None` for any other kind, whose content is not followed.
fn register(name: Name) -> Option<Register> {
    let full = name.full_register();
    let number = u8::try_from(full.number()).ok()?;
    if name.is_gpr() {
        Some(Register(number))
    } else if name.is_vector_register() {
        Some(Register(VECTORS + number))
    } else {
        None
    }
}

fn meaning(decoded: &Decoded) -> Meaning {
    exact(decoded).unwrap_or(Meaning::Other)
}

fn exact(decoded: &Decoded) -> Option<Meaning> {
    let (to, from) = (decoded.op0_register(), decoded.op1_register());
    let number = |at| decoded.try_immediate(at).ok();
    let add = |distance: u64| {
        Some(Meaning::Add {
            to: register(to)?,
            from: register(to)?,
            distance,
        })
    };
    let kinds = (decoded.mnemonic(), decoded.op0_kind(), decoded.op1_kind());
    let is_whole = to.is_gpr64();
    match kinds {
        (Mnemonic::Mov, OpKind::Register, OpKind::Register) if is_whole && from.is_gpr64() => {
            Some(Meaning::Add {
                to: register(to)?,
                from: register(from)?,
                distance: 0,
            })
        }
        (Mnemonic::Mov, OpKind::Register, OpKind::Memory) if is_whole => {
            Some(Meaning::Load([register(to), None]))
        }
        (Mnemonic::Mov, OpKind::Memory, OpKind::Register) if from.is_gpr64() => {
            Some(Meaning::Store([register(from), None]))
        }
        (Mnemonic::Mov, OpKind::Register, _) if is_whole || to.is_gpr32() => {
            let bits = to.size() * 8;
            Some(Meaning::Number {
                to: register(to)?,
                number: number(1)? & u64::MAX >> (64 - bits),
            })
        }
        (Mnemonic::Push, OpKind::Register, _) if is_whole => {
            Some(Meaning::Store([register(to), None]))
        }
        (Mnemonic::Pop, OpKind::Register, _) if is_whole => {
            Some(Meaning::Load([register(to), None]))
        }
        (Mnemonic::Lea, OpKind::Register, _) if is_whole => {
            if decoded.is_ip_rel_memory_operand() {
                return Some(Meaning::Number {
                    to: register(to)?,
                    number: decoded.ip_rel_memory_address(),
                });
            }
            let base = decoded.memory_base();
            let is_simple = decoded.memory_index() == Name::None && base.is_gpr64();
            is_simple.then_some(())?;
            Some(Meaning::Add {
                to: register(to)?,
                from: register(base)?,
                distance: decoded.memory_displacement64(),
            })
        }
        (Mnemonic::Add, OpKind::Register, _) if is_whole => add(number(1)?),
        (Mnemonic::Sub, OpKind::Register, _) if is_whole => add(number(1)?.wrapping_neg()),
        (Mnemonic::Inc, OpKind::Register, _) if is_whole => add(1),
        (Mnemonic::Dec, OpKind::Register, _) if is_whole => add(u64::MAX),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::code::x86::read;

    fn one(code: &[u8]) -> Flow {
        read(code, 0x1000)[0].flow.expect("is known")
    }

    #[test]
    fn what_an_instruction_reads_and_writes() {
        // What only forms an address is no data.
        for (code, read, written, data) in [
            (&[0x48, 0x31, 0xc9][..], &[][..], &[1][..], &[][..]), // xor rcx, rcx
            (&[0x66, 0x0f, 0x76, 0xd2], &[], &[34], &[]),          // pcmpeqd xmm2, xmm2
            (&[0x48, 0x85, 0xc9], &[1], &[], &[1]),                // test rcx, rcx
            (&[0x48, 0x01, 0xc8], &[0, 1], &[0], &[0, 1]),         // add rax, rcx
            (&[0x48, 0x03, 0x01], &[0, 1], &[0], &[0]),            // add rax, [rcx]
            (&[0x48, 0x0f, 0x44, 0xc1], &[0, 1], &[0], &[0, 1]),   // cmove rax, rcx
            (&[0x48, 0x89, 0x08], &[0, 1], &[], &[1]),             // mov [rax], rcx
            (&[0x48, 0x89, 0x00], &[0], &[], &[0]),                // mov [rax], rax
            (&[0x48, 0x87, 0x08], &[0, 1], &[1], &[1]),            // xchg [rax], rcx
            (&[0xf0, 0x48, 0x0f, 0xb1, 0x0b], &[0, 1, 3], &[0], &[0, 1]), // lock cmpxchg [rbx], rcx
            (&[0x0f, 0x11, 0x00], &[0, 32], &[], &[32]),           // movups [rax], xmm0
            (&[0x66, 0x48, 0x0f, 0x6e, 0xc1], &[1], &[32], &[1]),  // movq xmm0, rcx
            (&[0xff, 0x50, 0x10], &[0, 4], &[], &[]),              // call [rax + 0x10]
        ] {
            let flow = one(code);
            let found = [flow.read, flow.written, flow.data].map(Registers::numbers);
            assert_eq!(found, [read, written, data], "{code:x?}");
        }
        // The rest of the register stays.
        assert_eq!(
            one(&[0x44, 0x8a, 0x4f, 0x28]).partly.numbers(),
            [9],
            "mov r9b, [rdi + 0x28]"
        );
        assert_eq!(
            one(&[0x8b, 0x07]).partly.numbers(),
            [0; 0],
            "mov eax, [rdi]"
        );
    }

    #[test]
    fn where_an_instruction_touches_memory() {
        let touch = |base, distance, size, is_read, is_written| Touch {
            base,
            index: None,
            distance,
            size,
            is_read,
            is_written,
        };
        let indexed = Touch {
            index: Some(Register(1)),
            ..touch(Base::Register(Register(0)), None, 8, true, false)
        };
        let at = |number| Base::Register(Register(number));
        for (code, expected) in [
            (
                &[0x8b, 0x77, 0x38][..],
                &[touch(at(7), Some(0x38), 4, true, false)][..],
            ), // mov esi, [rdi + 0x38]
            (
                &[0xf0, 0x48, 0xff, 0x06],
                &[touch(at(6), Some(0), 8, true, true)],
            ), // lock inc qword ptr [rsi]
            (
                &[0xff, 0x50, 0x10],
                &[touch(at(0), Some(0x10), 8, true, false)],
            ), // call [rax + 0x10]
            (&[0x48, 0x8b, 0x04, 0xc8], &[indexed]), // mov rax, [rax + 8*rcx]
            (&[0x48, 0x8d, 0x47, 8], &[]),           // lea rax, [rdi + 8]
            (
                &[0x48, 0x89, 0x3c, 0x24],
                &[touch(at(4), Some(0), 8, false, true)],
            ), // mov [rsp], rdi
            (&[0x57], &[touch(at(4), Some(u64::MAX - 7), 8, false, true)]), // push rdi
            (&[0x0f, 0x1f, 0x40, 0], &[]),           // nop [rax]
            (
                &[0x64, 0x48, 0x89, 0x08],
                &[touch(Base::Thread, Some(0), 8, false, true)],
            ), // mov fs:[rax], rcx
            (
                &[0xf3, 0x48, 0xa5],
                &[
                    touch(at(6), None, 0, true, false),
                    touch(at(7), None, 0, true, true),
                ],
            ), // rep movsq
        ] {
            let mut found: Vec<_> = one(code).touches.into_iter().flatten().collect();
            found.sort_by_key(|touch| touch.is_written);
            assert_eq!(found, expected, "{code:x?}");
        }
    }

    #[test]
    fn what_is_known_exactly() {
        let add = |to, from, distance: i64| Meaning::Add {
            to: Register(to),
            from: Register(from),
            distance: distance.cast_unsigned(),
        };
        for (code, expected) in [
            (&[0x48, 0x89, 0xf8][..], add(0, 7, 0)),       // mov rax, rdi
            (&[0x48, 0x83, 0xc0, 0x40], add(0, 0, 0x40)),  // add rax, 0x40
            (&[0x48, 0x83, 0xec, 0x28], add(4, 4, -0x28)), // sub rsp, 0x28
            (&[0x48, 0x8d, 0x5c, 0x24, 0x10], add(3, 4, 0x10)), // lea rbx, [rsp + 0x10]
            (&[0x48, 0xff, 0xc8], add(0, 0, -1)),          // dec rax
            (&[0x01, 0xc8], Meaning::Other),               // add eax, ecx
            (&[0x83, 0xc0, 0x40], Meaning::Other),         // add eax, 0x40
            (&[0x48, 0x83, 0xe4, 0xc0], Meaning::Other),   // and rsp, -64
            (&[0x57], Meaning::Store([Some(Register(7)), None])), // push rdi
            (
                &[0xbf, 0x60, 0, 0, 0],
                Meaning::Number {
                    to: Register(7),
                    number: 0x60,
                },
            ), // mov edi, 0x60
        ] {
            assert_eq!(one(code).meaning, expected, "{code:x?}");
        }
        assert_eq!(
            one(&[0x57]).moved,
            Some((Register(4), u64::MAX - 7)),
            "push"
        );
        assert_eq!(
            one(&[0xff, 0x50, 0x10]).moved,
            None,
            "a call gives back what it took"
        );
        // A register of another kind may hold anything.
        let of_mask = read(&[0xc5, 0xf8, 0x90, 0x00], 0x1000)[0].flow; // kmovw k0, [rax]
        assert_eq!(of_mask, None);
    }
}
