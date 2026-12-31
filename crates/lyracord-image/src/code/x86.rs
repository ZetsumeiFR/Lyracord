use iced_x86::{
    Code, ConditionCode, Decoder, DecoderOptions, FlowControl, Instruction, InstructionInfoFactory,
    Mnemonic, OpAccess, OpKind, Register,
};

use super::{Branch, Stub, Use};

/// `endbr64` and the longest instruction.
pub(super) const STUB_LENGTH: usize = 4 + 15;

pub(super) fn scan(code: &[u8], start: u64, report: &mut impl FnMut(u64, u64)) {
    let inside = start..start + code.len() as u64;
    let mut decoder = Decoder::with_ip(64, code, start, DecoderOptions::NONE);
    let mut instruction = Instruction::default();
    while decoder.can_decode() {
        // An invalid instruction advances by at least one byte.
        decoder.decode_out(&mut instruction);
        if let Some(target) = image_address(&instruction) {
            let jumps = instruction.op0_kind() == OpKind::NearBranch64
                && instruction.flow_control() != FlowControl::Call;
            if !(jumps && inside.contains(&target)) {
                report(instruction.ip(), target);
            }
        }
    }
}

/// The address in the image that an instruction names: where it branches to, or its operand in
/// memory. Every query asks here, so that all of them see the same operands.
fn image_address(instruction: &Instruction) -> Option<u64> {
    if instruction.op0_kind() == OpKind::NearBranch64 {
        return Some(instruction.near_branch_target());
    }
    // Relative to the instruction with all 64 bits, and not to the thread's own data.
    let in_image = instruction.is_ip_rel_memory_operand()
        && instruction.memory_base() == Register::RIP
        && !matches!(instruction.memory_segment(), Register::FS | Register::GS);
    in_image.then(|| instruction.ip_rel_memory_address())
}

pub(super) fn usage(code: &[u8], address: u64) -> Option<Use> {
    let instruction = Decoder::with_ip(64, code, address, DecoderOptions::NONE).decode();
    image_address(&instruction)?;
    match instruction.flow_control() {
        FlowControl::Call => return Some(Use::Direct(Branch::Call)),
        FlowControl::UnconditionalBranch | FlowControl::ConditionalBranch => {
            return Some(Use::Direct(Branch::Jump));
        }
        FlowControl::IndirectCall if is_pointer_sized(&instruction) => {
            return Some(Use::Through(Branch::Call));
        }
        FlowControl::IndirectBranch if is_pointer_sized(&instruction) => {
            return Some(Use::Through(Branch::Jump));
        }
        _ => {}
    }
    if loads_pointer(&instruction) {
        return Some(Use::Load);
    }
    let mut factory = InstructionInfoFactory::new();
    // `lea` uses no memory at all.
    let memory = factory.info(&instruction).used_memory().first();
    Some(
        match memory.map_or(OpAccess::None, |memory| memory.access()) {
            OpAccess::Read | OpAccess::CondRead => Use::Read,
            OpAccess::Write
            | OpAccess::CondWrite
            | OpAccess::ReadWrite
            | OpAccess::ReadCondWrite => Use::Write,
            OpAccess::None | OpAccess::NoMemAccess => Use::Address,
        },
    )
}

/// Far branches and those with a 16-bit operand read something else than an address.
fn is_pointer_sized(instruction: &Instruction) -> bool {
    instruction.memory_size().size() == 8
}

/// `mov` and `cmov` of eight bytes from memory into a register, which is always a general one.
fn loads_pointer(instruction: &Instruction) -> bool {
    let moves = instruction.mnemonic() == Mnemonic::Mov
        || instruction.condition_code() != ConditionCode::None;
    moves
        && instruction.op_count() == 2
        && instruction.op0_kind() == OpKind::Register
        && instruction.op1_kind() == OpKind::Memory
        && is_pointer_sized(instruction)
}

pub(super) fn stub(code: &[u8], address: u64) -> Option<Stub> {
    let mut decoder = Decoder::with_ip(64, code, address, DecoderOptions::NONE);
    let mut instruction = decoder.decode();
    if instruction.code() == Code::Endbr64 {
        instruction = decoder.decode();
    }
    if instruction.flow_control() != FlowControl::IndirectBranch || !is_pointer_sized(&instruction)
    {
        return None;
    }
    image_address(&instruction).map(Stub::Slot)
}

#[cfg(test)]
mod tests;
