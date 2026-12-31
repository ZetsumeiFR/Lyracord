//! x86_64: entry instructions decoded with iced-x86 and re-encoded for the trampoline.
//!
//! The entry gets a 5-byte `jmp rel32` to a relay in the trampoline page, which holds an absolute
//! jump to the detour. The page is placed within ±2 GiB of the entry and of every address the
//! moved instructions refer to, so each of them keeps a 32-bit displacement.

#[cfg(test)]
mod tests;

use iced_x86::{
    Code, Decoder, DecoderOptions, Encoder, FlowControl, Instruction, MemoryOperand, Mnemonic,
    OpKind, Register,
};

use crate::HookError;
use crate::plan::{Built, Entry, Moved, Placement, Use, Window, check_use, offset};

/// How far a 32-bit displacement reaches.
pub(crate) const REACH: u64 = 1 << 31;
/// Bytes the hook writes at the entry.
pub(crate) const PATCH_LEN: usize = 5;
const ENDBR64: [u8; 4] = [0xf3, 0x0f, 0x1e, 0xfa];
/// Offset of the trampoline in its page, after the 14-byte relay.
const TRAMPOLINE: usize = 0x10;
/// Offset of the data slot (a return address) in the page.
const SLOT: usize = 0x100;

/// A moved instruction with its original bytes.
pub(crate) struct Insn {
    decoded: Instruction,
    bytes: Vec<u8>,
}

/// The address an instruction refers to relative to its own position: a branch or call target,
/// or a RIP-relative memory operand.
pub(crate) fn reference(instruction: &Instruction) -> Option<u64> {
    if instruction.is_ip_rel_memory_operand() {
        return Some(instruction.ip_rel_memory_address());
    }
    (0..instruction.op_count())
        .any(|operand| instruction.op_kind(operand) == OpKind::NearBranch64)
        .then(|| instruction.near_branch_target())
}

fn usage(instruction: &Instruction) -> Use {
    match instruction.flow_control() {
        FlowControl::UnconditionalBranch
        | FlowControl::ConditionalBranch
        | FlowControl::XbeginXabortXend => Use::Jump,
        FlowControl::Next
        | FlowControl::IndirectBranch
        | FlowControl::Return
        | FlowControl::Call
        | FlowControl::IndirectCall
        | FlowControl::Interrupt
        | FlowControl::Exception => Use::Refer,
    }
}

fn decode_all(bytes: &[u8], pc: u64) -> Result<Vec<Instruction>, HookError> {
    let mut decoder = Decoder::with_ip(64, bytes, pc, DecoderOptions::NONE);
    let mut all = Vec::new();
    while decoder.can_decode() {
        let instruction = decoder.decode();
        if instruction.is_invalid() {
            return Err(HookError::Undecodable {
                offset: offset(pc, instruction.ip()),
            });
        }
        all.push(instruction);
    }
    Ok(all)
}

/// Refuses what cannot run from the trampoline.
fn check_movable(instruction: &Instruction, at: usize, last: bool) -> Result<(), HookError> {
    let refuse = |reason| Err(HookError::Unmovable { offset: at, reason });
    if matches!(
        instruction.mnemonic(),
        Mnemonic::Loop
            | Mnemonic::Loope
            | Mnemonic::Loopne
            | Mnemonic::Jrcxz
            | Mnemonic::Jecxz
            | Mnemonic::Xbegin
    ) {
        return refuse("it has no form that reaches its target from the trampoline");
    }
    let call = matches!(
        instruction.flow_control(),
        FlowControl::Call | FlowControl::IndirectCall
    );
    if !call {
        return Ok(());
    }
    if !last {
        return refuse("a call followed by more moved bytes would return into the trampoline");
    }
    if !matches!(instruction.code(), Code::Call_rel32_64 | Code::Call_rm64) {
        return refuse("this form of call is not supported");
    }
    // The moved call pushes before it reads its operand. The stack pointer is never an index, and
    // ESP is the base under an address-size prefix.
    let source = match instruction.op0_kind() {
        OpKind::Register => instruction.op0_register(),
        OpKind::Memory => instruction.memory_base(),
        _ => Register::None,
    };
    if source.full_register() == Register::RSP {
        return refuse("the call finds its target through the stack pointer");
    }
    Ok(())
}

/// Decides which entry instructions move, refusing entries that cannot be hooked.
pub(crate) fn prepare(bytes: &[u8], pc: u64, page: u64) -> Result<Entry<Insn>, HookError> {
    let keep = if bytes.starts_with(&ENDBR64) {
        ENDBR64.len()
    } else {
        0
    };
    let needed = keep + PATCH_LEN;
    if bytes.len() < needed {
        return Err(HookError::TooShort {
            needed,
            available: bytes.len(),
        });
    }
    let all = decode_all(bytes, pc)?;
    let (start, patch_end) = (pc + keep as u64, pc + needed as u64);
    for instruction in &all {
        if let Some(to) = reference(instruction) {
            check_use(pc, patch_end, (instruction.ip(), to), usage(instruction))?;
        }
    }
    let covered: Vec<&Instruction> = all
        .iter()
        .filter(|i| i.ip() >= start && i.ip() < patch_end)
        .collect();
    let resume = covered.last().map_or(start, |last| last.next_ip());
    let mut window =
        Window::around(start, REACH, page).within(Window::around(resume, REACH, page))?;
    let mut moved = Vec::with_capacity(covered.len());
    for (index, instruction) in covered.iter().enumerate() {
        let at = offset(pc, instruction.ip());
        check_movable(instruction, at, index + 1 == covered.len())?;
        if let Some(to) = reference(instruction) {
            window = window.within(Window::around(to, REACH, page))?;
        }
        let bytes = bytes[at..at + instruction.len()].to_vec();
        moved.push(Moved {
            offset: at,
            insn: Insn {
                decoded: **instruction,
                bytes,
            },
        });
    }
    Ok(Entry {
        keep,
        moved,
        moved_len: offset(start, resume),
        window,
    })
}

fn encode(
    instruction: &Instruction,
    ip: u64,
    at: usize,
    out: &mut Vec<u8>,
) -> Result<(), HookError> {
    let mut encoder = Encoder::new(64);
    encoder
        .encode(instruction, ip)
        .map_err(|_| HookError::Unmovable {
            offset: at,
            reason: "it does not reach its target from the trampoline",
        })?;
    out.extend(encoder.take_buffer());
    Ok(())
}

/// `jmp rel32` from `from` to `to`, if in reach.
fn jump(from: u64, to: u64) -> Result<[u8; 5], HookError> {
    let displacement = i32::try_from(to.wrapping_sub(from + 5).cast_signed())
        .map_err(|_| HookError::NoNearMemory)?;
    let [a, b, c, d] = displacement.to_le_bytes();
    Ok([0xe9, a, b, c, d])
}

/// Writes the relay and the trampoline for `entry` into a page at `at.page`.
pub(crate) fn build(entry: &Entry<Insn>, at: Placement) -> Result<Built, HookError> {
    let mut page = vec![0xcc; SLOT + 8];
    page[..6].copy_from_slice(&[0xff, 0x25, 0, 0, 0, 0]);
    page[6..14].copy_from_slice(&at.detour.to_le_bytes());
    let base = at.page + TRAMPOLINE as u64;
    let slot = at.page + SLOT as u64;
    let mut code = ENDBR64[..entry.keep].to_vec();
    for Moved { offset, insn } in &entry.moved {
        let ip = base + code.len() as u64;
        let decoded = &insn.decoded;
        if matches!(
            decoded.flow_control(),
            FlowControl::Call | FlowControl::IndirectCall
        ) {
            // Push the original return address and jump: the callee returns into the function
            // itself, so return addresses and unwinding see the original code.
            page[SLOT..].copy_from_slice(&decoded.next_ip().to_le_bytes());
            let push_slot = MemoryOperand::with_base_displ(Register::RIP, slot.cast_signed());
            let push = Instruction::with1(Code::Push_rm64, push_slot)
                .map_err(|_| HookError::NoNearMemory)?;
            encode(&push, ip, *offset, &mut code)?;
            let mut jump = *decoded;
            jump.set_code(if decoded.code() == Code::Call_rel32_64 {
                Code::Jmp_rel32_64
            } else {
                Code::Jmp_rm64
            });
            encode(&jump, base + code.len() as u64, *offset, &mut code)?;
        } else if reference(decoded).is_some() {
            let mut near = *decoded;
            near.as_near_branch();
            encode(&near, ip, *offset, &mut code)?;
        } else {
            code.extend_from_slice(&insn.bytes);
        }
    }
    let resume = at.pc + (entry.keep + entry.moved_len) as u64;
    code.extend(jump(base + code.len() as u64, resume)?);
    assert!(
        TRAMPOLINE + code.len() <= SLOT,
        "at most five moved instructions fit before the slot"
    );
    page[TRAMPOLINE..TRAMPOLINE + code.len()].copy_from_slice(&code);
    let patch = jump(at.pc + entry.keep as u64, at.page)?.to_vec();
    Ok(Built {
        bytes: page,
        trampoline: TRAMPOLINE,
        patch,
    })
}
