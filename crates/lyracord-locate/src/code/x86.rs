mod flow;

use iced_x86::{
    Code, ConditionCode, Decoder, DecoderOptions, FlowControl, Instruction as Decoded,
    InstructionInfo, InstructionInfoFactory, Mnemonic, OpAccess, OpKind, Register as Name,
};

use super::{
    Comparison, Condition, Control, Extension, Instruction, Load, Offset, Operation, Place,
    Register,
};

/// RDI, RSI, RDX, RCX, R8, R9.
pub(super) const ARGUMENTS: &[u8] = &[7, 6, 2, 1, 8, 9];

/// RAX, RCX, RDX, RSI, RDI, R8 to R11: what a called function may change.
pub(super) const CHANGED_BY_CALL: u32 = 0b1111_1100_0111;

pub(super) const STACK: u8 = 4;

pub(super) fn read(code: &[u8], start: u64) -> Vec<Instruction> {
    let mut factory = InstructionInfoFactory::new();
    Decoder::with_ip(64, code, start, DecoderOptions::NONE)
        .into_iter()
        .map(|decoded| {
            let (control, changed_by_call) = control(&decoded);
            let info = factory.info(&decoded);
            Instruction {
                address: decoded.ip(),
                next: decoded.next_ip(),
                operation: operation(&decoded),
                changed: used(info, is_change) | changed_by_call,
                // A called function may do anything with the flags.
                keeps_comparison: decoded.rflags_modified() == 0 && control != Control::Call,
                control,
                flow: flow::flow(&decoded, info),
            }
        })
        .collect()
}

fn register(name: Name) -> Option<Register> {
    let number = u8::try_from(name.full_register().number()).ok()?;
    (name.is_gpr() && number != STACK).then_some(Register(number))
}

fn is_change(access: OpAccess) -> bool {
    match access {
        OpAccess::None | OpAccess::Read | OpAccess::CondRead | OpAccess::NoMemAccess => false,
        OpAccess::Write | OpAccess::CondWrite | OpAccess::ReadWrite | OpAccess::ReadCondWrite => {
            true
        }
    }
}

/// The registers that an instruction uses in this way.
fn used(info: &InstructionInfo, is_wanted: impl Fn(OpAccess) -> bool) -> u32 {
    info.used_registers()
        .iter()
        .filter(|used| is_wanted(used.access()))
        .filter_map(|used| register(used.register()))
        .fold(0, |used, register| used | 1 << register.0)
}

/// Where the instruction leads, and the registers that a function it calls may change.
fn control(decoded: &Decoded) -> (Control, u32) {
    if decoded.code() == Code::INVALID {
        return (Control::Unknown, 0);
    }
    let named =
        || (decoded.op0_kind() == OpKind::NearBranch64).then(|| decoded.near_branch_target());
    let control = match decoded.flow_control() {
        FlowControl::Next => Control::Next,
        FlowControl::UnconditionalBranch => named().map_or(Control::Unknown, Control::Jump),
        FlowControl::ConditionalBranch => {
            named().map_or(Control::Unknown, |target| Control::Branch {
                target,
                condition: condition(decoded.condition_code()),
            })
        }
        // Only jumps with a whole address. Far ones and those of 16 bits read something else.
        FlowControl::IndirectBranch if decoded.code() != Code::Jmp_rm64 => Control::Unknown,
        FlowControl::IndirectBranch => match decoded.op0_kind() {
            OpKind::Register => {
                register(decoded.op0_register()).map_or(Control::Unknown, Control::JumpToRegister)
            }
            OpKind::Memory => {
                load(decoded, 8, false).map_or(Control::Unknown, Control::JumpThrough)
            }
            _ => Control::Unknown,
        },
        FlowControl::Return => match decoded.mnemonic() {
            Mnemonic::Ret => Control::Return,
            _ => Control::Unknown,
        },
        FlowControl::Call | FlowControl::IndirectCall => return (Control::Call, CHANGED_BY_CALL),
        // UD2 and the other ways to stop. A breakpoint is filling between functions.
        FlowControl::Exception => Control::Stop,
        FlowControl::Interrupt => match decoded.mnemonic() {
            Mnemonic::Int3 => Control::Stop,
            _ => Control::Unknown,
        },
        FlowControl::XbeginXabortXend => Control::Unknown,
    };
    (control, 0)
}

fn condition(code: ConditionCode) -> Condition {
    match code {
        ConditionCode::b => Condition::Below,
        ConditionCode::ae => Condition::NotBelow,
        ConditionCode::a => Condition::Above,
        ConditionCode::be => Condition::NotAbove,
        _ => Condition::Other,
    }
}

/// The register that an operand in memory counts from, when the whole of it is used.
fn address_register(decoded: &Decoded) -> Option<Register> {
    let base = decoded.memory_base();
    base.is_gpr64().then(|| register(base))?
}

/// The load an operand in memory stands for. `None` for the thread's own data and the stack.
fn load(decoded: &Decoded, size: u8, is_signed: bool) -> Option<Load> {
    if matches!(decoded.memory_segment(), Name::FS | Name::GS) {
        return None;
    }
    let (base, distance) = if decoded.is_ip_rel_memory_operand() {
        (Place::Fixed(decoded.ip_rel_memory_address()), 0)
    } else {
        let base = address_register(decoded)?;
        (Place::Register(base), decoded.memory_displacement64())
    };
    let index = match decoded.memory_index() {
        Name::None => None,
        name => Some(Offset {
            register: register(name)?,
            extension: Extension::None,
            factor: decoded.memory_index_scale(),
        }),
    };
    Some(Load {
        base,
        index,
        distance,
        size,
        is_signed,
    })
}

fn operation(decoded: &Decoded) -> Operation {
    known_operation(decoded)
        .or_else(|| comparison(decoded).map(Operation::Compare))
        .or_else(|| limited(decoded))
        .unwrap_or(Operation::Other)
}

/// A comparison of the low part of a register with a number.
fn comparison(decoded: &Decoded) -> Option<Comparison> {
    let name = decoded.op0_register();
    let has_number = decoded.mnemonic() == Mnemonic::Cmp
        && decoded.op0_kind() == OpKind::Register
        && decoded.try_immediate(1).is_ok();
    let is_second_byte = matches!(name, Name::AH | Name::BH | Name::CH | Name::DH);
    if !has_number || is_second_byte {
        return None;
    }
    let bits = u8::try_from(name.size() * 8).ok()?;
    Some(Comparison {
        register: register(name)?,
        bits,
        with: decoded.immediate(1) & u64::MAX >> (64 - bits),
    })
}

/// Calculations with half a register, which make the other half zero.
fn limited(decoded: &Decoded) -> Option<Operation> {
    if decoded.op0_kind() != OpKind::Register || !decoded.op0_register().is_gpr32() {
        return None;
    }
    let number = || decoded.try_immediate(1).ok();
    let all = u64::from(u32::MAX);
    let highest = match decoded.mnemonic() {
        Mnemonic::And => number().map_or(all, |mask| mask & all),
        // By zero bits they may leave the register alone.
        Mnemonic::Shr => all >> number().map(|bits| bits & 31).filter(|bits| *bits != 0)?,
        Mnemonic::Mov
        | Mnemonic::Movsx
        | Mnemonic::Lea
        | Mnemonic::Add
        | Mnemonic::Sub
        | Mnemonic::Inc
        | Mnemonic::Dec
        | Mnemonic::Neg
        | Mnemonic::Not
        | Mnemonic::Or
        | Mnemonic::Xor => all,
        _ => return None,
    };
    let to = register(decoded.op0_register())?;
    Some(Operation::Limited { to, highest })
}

fn known_operation(decoded: &Decoded) -> Option<Operation> {
    if decoded.op0_kind() != OpKind::Register {
        return None;
    }
    let to = register(decoded.op0_register())?;
    let is_whole = decoded.op0_register().is_gpr64();
    // The upper half becomes zero.
    let is_half = decoded.op0_register().is_gpr32();
    let from = || register(decoded.op1_register());
    Some(match (decoded.mnemonic(), decoded.op1_kind()) {
        (Mnemonic::Lea, OpKind::Memory) if is_whole => {
            if decoded.is_ip_rel_memory_operand() {
                let address = decoded.ip_rel_memory_address();
                return Some(Operation::Form { to, address });
            }
            let first = address_register(decoded)?;
            let distance = decoded.memory_displacement64();
            if decoded.memory_index() == Name::None {
                Operation::Move {
                    to,
                    from: first,
                    distance,
                }
            } else if distance == 0 {
                Operation::Sum {
                    to,
                    first,
                    second: register(decoded.memory_index())?,
                    extension: Extension::None,
                    factor: decoded.memory_index_scale(),
                }
            } else {
                return None;
            }
        }
        (Mnemonic::Mov, OpKind::Register) if is_whole => Operation::Copy {
            to,
            from: from()?,
            extension: Extension::None,
        },
        (Mnemonic::Mov, OpKind::Register) if is_half => Operation::Copy {
            to,
            from: from()?,
            extension: Extension::Zero { bytes: 4 },
        },
        (Mnemonic::Movzx, OpKind::Register) if is_whole || is_half => {
            let name = decoded.op1_register();
            if matches!(name, Name::AH | Name::BH | Name::CH | Name::DH) {
                return None;
            }
            let bytes = u8::try_from(name.size()).ok()?;
            Operation::Copy {
                to,
                from: from()?,
                extension: Extension::Zero { bytes },
            }
        }
        (Mnemonic::Movsxd, OpKind::Register) if is_whole => Operation::Copy {
            to,
            from: from()?,
            extension: Extension::Sign32,
        },
        (Mnemonic::Mov | Mnemonic::Movzx, OpKind::Memory) if is_whole || is_half => {
            Operation::Load {
                to,
                load: load(decoded, size(decoded)?, false)?,
            }
        }
        (Mnemonic::Movsxd | Mnemonic::Movsx, OpKind::Memory) if is_whole => Operation::Load {
            to,
            load: load(decoded, size(decoded)?, true)?,
        },
        (Mnemonic::Add, OpKind::Register) if is_whole => Operation::Sum {
            to,
            first: to,
            second: from()?,
            extension: Extension::None,
            factor: 1,
        },
        _ => return None,
    })
}

/// How many bytes the instruction reads.
fn size(decoded: &Decoded) -> Option<u8> {
    u8::try_from(decoded.memory_size().size()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(code: &[u8]) -> Instruction {
        read(code, 0x1000)[0]
    }

    #[test]
    fn the_displacement_moves_the_place_of_a_load() {
        // movsxd rax, dword ptr [rdx + 4*rdi + 8]
        let instruction = one(&[0x48, 0x63, 0x44, 0xba, 0x08]);
        let load = Load {
            base: Place::Register(Register(2)),
            index: Some(Offset {
                register: Register(7),
                extension: Extension::None,
                factor: 4,
            }),
            distance: 8,
            size: 4,
            is_signed: true,
        };
        let to = Register(0);
        assert_eq!(instruction.operation, Operation::Load { to, load });
    }

    #[test]
    fn what_is_not_followed_names_all_it_changes() {
        let changed = |code: &[u8]| one(code).changed().map(Register::index).collect::<Vec<_>>();
        assert_eq!(changed(&[0x48, 0x29, 0xc2]), [2], "sub rdx, rax");
        assert_eq!(changed(&[0x48, 0x87, 0xd0]), [0, 2], "xchg rax, rdx");
        assert_eq!(changed(&[0xb0, 1]), [0], "mov al, 1");
        assert_eq!(
            changed(&[0xff, 0xd0]),
            [0, 1, 2, 6, 7, 8, 9, 10, 11],
            "call rax"
        );
        for code in [
            &[0x48, 0x29, 0xc2][..],
            &[0xb0, 1],
            &[0x67, 0x48, 0x8b, 0x02],
        ] {
            assert_eq!(one(code).operation, Operation::Other, "{code:x?}");
        }
    }

    #[test]
    fn what_proves_the_size_of_an_index() {
        let compare = |register, bits, with| {
            Operation::Compare(Comparison {
                register: Register(register),
                bits,
                with,
            })
        };
        let limited = |to, highest| Operation::Limited {
            to: Register(to),
            highest,
        };
        for (code, operation) in [
            (&[0x83, 0xff, 0x05][..], compare(7, 32, 5)), // cmp edi, 5
            (&[0x83, 0xff, 0xff], compare(7, 32, 0xffff_ffff)), // cmp edi, -1
            (&[0x48, 0x83, 0xff, 0xff], compare(7, 64, u64::MAX)), // cmp rdi, -1
            (&[0x40, 0x80, 0xff, 0x05], compare(7, 8, 5)), // cmp dil, 5
            (&[0x80, 0xfc, 0x05], Operation::Other),      // cmp ah, 5
            (&[0x39, 0xf7], Operation::Other),            // cmp edi, esi
            (&[0x83, 0xe0, 0x07], limited(0, 7)),         // and eax, 7
            (&[0x83, 0xe0, 0xf8], limited(0, 0xffff_fff8)), // and eax, -8
            (&[0xc1, 0xe8, 0x1c], limited(0, 15)),        // shr eax, 28
            (&[0xd3, 0xe8], Operation::Other),            // shr eax, cl
            (&[0x8d, 0x47, 0xff], limited(0, 0xffff_ffff)), // lea eax, [rdi - 1]
            (&[0x48, 0x83, 0xe0, 0x07], Operation::Other), // and rax, 7
            (&[0x0f, 0xbc, 0xc7], Operation::Other),      // bsf eax, edi
        ] {
            assert_eq!(one(code).operation, operation, "{code:x?}");
        }
        let keeps = |code| one(code).keeps_comparison;
        assert!(keeps(&[0x89, 0xf8]), "mov eax, edi");
        assert!(keeps(&[0x77, 0x00]), "ja");
        assert!(!keeps(&[0xff, 0xc7]), "inc edi");
        assert!(!keeps(&[0xe8, 0, 0, 0, 0]), "call");
        for (code, condition) in [
            (0x72, Condition::Below),
            (0x73, Condition::NotBelow),
            (0x76, Condition::NotAbove),
            (0x77, Condition::Above),
            (0x7f, Condition::Other),
            (0x74, Condition::Other),
        ] {
            let target = 0x1002;
            assert_eq!(
                one(&[code, 0]).control,
                Control::Branch { target, condition }
            );
        }
    }

    #[test]
    fn a_way_on_that_is_not_known_is_said() {
        assert_eq!(one(&[0x06]).control, Control::Unknown, "no instruction");
        assert_eq!(one(&[0xff, 0x28]).control, Control::Unknown, "a far jump");
        assert_eq!(
            one(&[0xff, 0x64, 0x24, 8]).control,
            Control::Unknown,
            "from the stack"
        );
        assert_eq!(
            one(&[0x64, 0xff, 0x20]).control,
            Control::Unknown,
            "from the thread"
        );
        assert_eq!(one(&[0xcf]).control, Control::Unknown, "iret");
        assert_eq!(one(&[0xc3]).control, Control::Return);
        assert_eq!(
            one(&[0xff, 0xe0]).control,
            Control::JumpToRegister(Register(0))
        );
    }
}
