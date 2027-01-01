//! Pointers that the loader writes: `RELA`, `RELR` and the slots of the global offset table.

use object::elf;

use crate::bytes::{u16_at, u32_at, u64_at};
use crate::error::{Error, Result};
use crate::layout::{Layout, MemoryAddress};
use crate::pointers::{Collector, Pointers};

const RELA_SIZE: usize = 24;
const SYMBOL_SIZE: u64 = 24;

#[derive(Default)]
struct Dynamic {
    rela: (u64, u64),
    plt: (u64, u64),
    relr: (u64, u64),
    symbols: u64,
    names: u64,
}

/// What a relocation takes from the symbol it names.
enum Symbol {
    /// The address, in this image.
    Defined(u64),
    /// Another library's: where its name starts in the table of names.
    Imported(u64),
    /// Nothing that a file could tell.
    Unknown,
}

pub(crate) fn read(layout: &Layout, dynamic: &[u8]) -> Result<Pointers> {
    let dynamic = parse_dynamic(layout, dynamic)?;
    let mut collector = Collector::new(layout);
    for table in [dynamic.rela, dynamic.plt] {
        for entry in part(layout, table)?.as_chunks::<RELA_SIZE>().0 {
            read_rela(layout, &mut collector, &dynamic, entry)?;
        }
    }
    read_relr(layout, &mut collector, part(layout, dynamic.relr)?)?;
    Ok(collector.finish())
}

fn parse_dynamic(layout: &Layout, bytes: &[u8]) -> Result<Dynamic> {
    let mut dynamic = Dynamic::default();
    for entry in bytes.as_chunks::<16>().0 {
        let (Some(tag), Some(value)) = (u64_at(entry, 0), u64_at(entry, 8)) else {
            break;
        };
        // Some loaders replace these addresses by memory addresses once the program runs.
        let address = || {
            if layout.is_loaded(value) {
                value
            } else {
                layout
                    .address_of_memory(MemoryAddress(value))
                    .map_or(value, |address| address.0)
            }
        };
        match elf::DynamicTag(tag.cast_signed()) {
            elf::DT_NULL => break,
            elf::DT_RELA => dynamic.rela.0 = address(),
            elf::DT_RELASZ => dynamic.rela.1 = value,
            elf::DT_JMPREL => dynamic.plt.0 = address(),
            elf::DT_PLTRELSZ => dynamic.plt.1 = value,
            elf::DT_RELR => dynamic.relr.0 = address(),
            elf::DT_RELRSZ => dynamic.relr.1 = value,
            elf::DT_SYMTAB => dynamic.symbols = address(),
            elf::DT_STRTAB => dynamic.names = address(),
            elf::DT_RELAENT if value != RELA_SIZE as u64 => {
                return Err(Error::Malformed("relocation size"));
            }
            _ => {}
        }
    }
    Ok(dynamic)
}

fn part(layout: &Layout, (address, size): (u64, u64)) -> Result<&[u8]> {
    if size == 0 {
        return Ok(&[]);
    }
    usize::try_from(size)
        .ok()
        .and_then(|size| layout.bytes(address, size))
        .ok_or(Error::Truncated("the relocations"))
}

fn read_rela(
    layout: &Layout,
    collector: &mut Collector<'_>,
    dynamic: &Dynamic,
    entry: &[u8],
) -> Result<()> {
    let field = |offset| u64_at(entry, offset).ok_or(Error::Truncated("the relocations"));
    let (slot, info, addend) = (field(0)?, field(8)?, field(16)?);
    let kind = elf::RelocationType(info as u32);
    collector.visit(slot)?;
    match kind {
        elf::R_X86_64_RELATIVE => collector.insert(slot, addend),
        elf::R_X86_64_64 | elf::R_X86_64_GLOB_DAT | elf::R_X86_64_JUMP_SLOT => {
            match symbol(layout, dynamic.symbols, info >> 32)? {
                Symbol::Defined(address) => collector.insert(slot, address.wrapping_add(addend)),
                Symbol::Imported(name) => collector.import(slot, dynamic.names.wrapping_add(name)),
                Symbol::Unknown => {}
            }
        }
        // Thread-local, copied and computed values are not pointers into the image.
        _ => {}
    }
    Ok(())
}

fn symbol(layout: &Layout, symbols: u64, index: u64) -> Result<Symbol> {
    let bytes = symbols
        .checked_add(index * SYMBOL_SIZE)
        .and_then(|address| layout.bytes(address, SYMBOL_SIZE as usize))
        .ok_or(Error::Truncated("the dynamic symbols"))?;
    let kind = elf::SymbolType(bytes[4] & 0x0f);
    let elsewhere = u16_at(bytes, 6) == Some(0);
    // The loader calls an indirect function to learn the address, which a file cannot tell.
    if kind == elf::STT_TLS || (kind == elf::STT_GNU_IFUNC && !elsewhere) {
        return Ok(Symbol::Unknown);
    }
    Ok(if !elsewhere {
        u64_at(bytes, 8).map_or(Symbol::Unknown, Symbol::Defined)
    } else {
        // The first entry stands for no symbol and has no name.
        match u32_at(bytes, 0) {
            Some(name @ 1..) => Symbol::Imported(name.into()),
            _ => Symbol::Unknown,
        }
    })
}

/// Slots whose target is stored in the slot itself; each odd word marks up to 63 further slots.
fn read_relr(layout: &Layout, collector: &mut Collector<'_>, table: &[u8]) -> Result<()> {
    let mut next = 0_u64;
    let mut relocate = |slot: u64| -> Result<()> {
        collector.visit(slot)?;
        if let Some(target) = layout.bytes(slot, 8).and_then(|bytes| u64_at(bytes, 0)) {
            collector.insert(slot, target);
        }
        Ok(())
    };
    for word in table.as_chunks::<8>().0 {
        let word = u64::from_le_bytes(*word);
        if word & 1 == 0 {
            relocate(word)?;
            next = word.wrapping_add(8);
        } else {
            for bit in (1..64).filter(|bit| word >> bit & 1 == 1) {
                relocate(next.wrapping_add((bit - 1) * 8))?;
            }
            next = next.wrapping_add(63 * 8);
        }
    }
    Ok(())
}
