//! The decoders against an independent disassembler (`objdump`) over large system libraries,
//! without running any of their code. For every instruction both see, they must agree on its
//! length (x86_64) and on whether it refers to an address relative to itself and which: an
//! instruction the engine would copy unchanged although it is relative would move silently wrong.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

/// What `objdump` printed for one instruction.
struct Line {
    address: u64,
    bytes: Vec<u8>,
    text: String,
}

/// Comparison totals for one library.
#[derive(Debug, Default)]
struct Totals {
    compared: usize,
    relative: usize,
    refused: usize,
    unknown_to_objdump: usize,
    silent: Vec<String>,
}

fn parse(line: &str) -> Option<Line> {
    let (address, rest) = line.trim_start().split_once(':')?;
    let address = u64::from_str_radix(address.trim(), 16).ok()?;
    let mut fields = rest.trim_start_matches([' ', '\t']).splitn(2, '\t');
    let raw = fields.next()?;
    let bytes: Vec<u8> = raw
        .split_whitespace()
        .flat_map(|token| {
            // llvm-objdump prints an arm64 word as one token, GNU objdump x86 bytes one by one.
            let value = u32::from_str_radix(token, 16).unwrap_or(0);
            if token.len() == 8 {
                value.to_le_bytes().to_vec()
            } else {
                vec![value.to_le_bytes()[0]]
            }
        })
        .collect();
    let text = fields.next()?.trim().to_owned();
    (!bytes.is_empty()).then_some(Line {
        address,
        bytes,
        text,
    })
}

/// Runs `objdump` with `args` and feeds every instruction line to `compare`.
fn each_instruction(args: &[&str], mut compare: impl FnMut(Line)) {
    let mut child = Command::new("objdump")
        .args(args)
        .stdout(Stdio::piped())
        .spawn()
        .expect("objdump runs");
    let stdout = child.stdout.take().expect("piped stdout");
    for line in BufReader::new(stdout).lines() {
        if let Some(line) = parse(&line.expect("objdump prints text")) {
            compare(line);
        }
    }
    assert!(
        child.wait().expect("objdump exits").success(),
        "objdump {args:?} succeeds"
    );
}

fn hex(text: &str) -> Option<u64> {
    let digits = text.trim().trim_start_matches("0x");
    let digits = digits.split(|c: char| !c.is_ascii_hexdigit()).next()?;
    u64::from_str_radix(digits, 16).ok()
}

#[cfg(target_arch = "x86_64")]
mod x86_64 {
    use iced_x86::{Decoder, DecoderOptions};

    use super::{Line, Totals, each_instruction, hex};
    use crate::x86::reference;

    /// The address objdump says the instruction refers to relative to itself.
    fn objdump_reference(text: &str) -> Option<u64> {
        if let Some((_, comment)) = text.split_once("# ")
            && text.contains("rip")
        {
            return hex(comment);
        }
        let words: Vec<&str> = text.split_whitespace().collect();
        let prefix = |word: &&&str| {
            matches!(
                **word,
                "bnd" | "notrack" | "data16" | "addr32" | "cs" | "ds" | "es" | "fs" | "gs" | "ss"
            ) || word.starts_with("rex")
        };
        let skip = words.iter().take_while(prefix).count();
        let mnemonic = words.get(skip)?;
        let operand = words.get(skip + 1)?;
        let branch = mnemonic.starts_with('j')
            || matches!(*mnemonic, "call" | "loop" | "loope" | "loopne" | "xbegin");
        let bare = operand.chars().all(|c| c.is_ascii_hexdigit());
        if branch && bare { hex(operand) } else { None }
    }

    fn compare(line: Line, totals: &mut Totals) {
        if line.text.starts_with("(bad)") {
            totals.unknown_to_objdump += 1;
            return;
        }
        let mut decoder = Decoder::with_ip(64, &line.bytes, line.address, DecoderOptions::NONE);
        let instruction = decoder.decode();
        totals.compared += 1;
        if instruction.is_invalid() {
            totals.refused += 1;
            return;
        }
        let theirs = objdump_reference(&line.text);
        let ours = reference(&instruction);
        totals.relative += usize::from(theirs.is_some());
        if instruction.len() != line.bytes.len() || theirs != ours {
            totals.silent.push(format!(
                "{:#x} {}: length {} vs {}, reference {ours:x?} vs {theirs:x?}",
                line.address,
                line.text,
                instruction.len(),
                line.bytes.len()
            ));
        }
    }

    #[test]
    fn decoder_agrees_with_objdump_on_system_libraries() {
        let libraries = [
            "/usr/lib/x86_64-linux-gnu/libc.so.6",
            "/usr/lib/x86_64-linux-gnu/libstdc++.so.6",
            "/usr/lib/x86_64-linux-gnu/libcrypto.so.3",
            "/usr/lib/x86_64-linux-gnu/libgtk-3.so.0",
        ];
        for library in libraries {
            let mut totals = Totals::default();
            each_instruction(&["-d", "-w", "-M", "intel", library], |line| {
                compare(line, &mut totals)
            });
            println!("{library}: {totals:?}");
            assert!(totals.compared > 100_000, "{library} has code");
            assert!(
                totals.silent.is_empty(),
                "{library}: {:#?}",
                &totals.silent[..totals.silent.len().min(20)]
            );
        }
    }
}

#[cfg(target_arch = "aarch64")]
mod aarch64 {
    use super::{Line, Totals, each_instruction, hex};
    use crate::arm64::decode::{Insn, decode};

    /// The address objdump says the instruction refers to relative to itself.
    fn objdump_reference(address: u64, text: &str) -> Option<u64> {
        let (mnemonic, operands) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let relative = matches!(
            mnemonic,
            "b" | "bl" | "cbz" | "cbnz" | "tbz" | "tbnz" | "adr" | "adrp"
        ) || mnemonic.starts_with("b.")
            || mnemonic.starts_with("bc.")
            || (matches!(mnemonic, "ldr" | "ldrsw" | "prfm") && !operands.contains('['));
        if !relative {
            return None;
        }
        // llvm-objdump prints ADRP's page number and, after `;`, the address it computes.
        if let Some((_, comment)) = text.split_once("; ") {
            return hex(comment);
        }
        let last = operands.split(", ").last()?.split(" <").next()?.trim();
        if let Some(offset) = last.strip_prefix('#') {
            let (negative, digits) = offset
                .strip_prefix('-')
                .map_or((false, offset), |d| (true, d));
            let value = if let Some(h) = digits.strip_prefix("0x") {
                hex(h)?
            } else {
                digits.parse().ok()?
            };
            return Some(if negative {
                address.wrapping_sub(value)
            } else {
                address.wrapping_add(value)
            });
        }
        hex(last)
    }

    fn compare(line: Line, totals: &mut Totals) {
        let Ok(word) = <[u8; 4]>::try_from(line.bytes.as_slice()) else {
            return;
        };
        totals.compared += 1;
        if line.text.starts_with("<unknown>") || line.text.starts_with(".inst") {
            totals.unknown_to_objdump += 1;
        }
        let insn = decode(u32::from_le_bytes(word), line.address);
        if matches!(insn, Insn::Unknown(_)) {
            totals.refused += 1;
            return;
        }
        let theirs = objdump_reference(line.address, &line.text);
        let ours = insn.reference();
        totals.relative += usize::from(theirs.is_some());
        if theirs != ours {
            totals.silent.push(format!(
                "{:#x} {}: {ours:x?} vs {theirs:x?}",
                line.address, line.text
            ));
        }
    }

    #[test]
    fn decoder_agrees_with_objdump_on_system_libraries() {
        let libraries = [
            "/usr/lib/dyld",
            "/Library/Developer/CommandLineTools/usr/lib/libclang.dylib",
            "/Library/Developer/CommandLineTools/usr/bin/clang",
        ];
        let mut found = 0;
        for library in libraries
            .iter()
            .filter(|path| std::path::Path::new(path).exists())
        {
            found += 1;
            let mut totals = Totals::default();
            let args = ["-d", "--no-symbolic-operands", "--arch=arm64e", library];
            let args = if library.ends_with("dyld") {
                &args[..]
            } else {
                &["-d", "--no-symbolic-operands", library][..]
            };
            each_instruction(args, |line| compare(line, &mut totals));
            println!("{library}: {totals:?}");
            assert!(totals.compared > 100_000, "{library} has code");
            assert!(
                totals.silent.is_empty(),
                "{library}: {:#?}",
                &totals.silent[..totals.silent.len().min(20)]
            );
        }
        assert!(found >= 2, "at least two system libraries are present");
    }
}
