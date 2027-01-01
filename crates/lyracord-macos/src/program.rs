//! Adds a library to the list of those that a program needs.

/// What is wrong with the program's file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ProgramError {
    #[error("it is not a program for Apple Silicon")]
    Kind,
    #[error("its header is damaged")]
    Damaged,
    #[error("its header has no room for another library")]
    Room,
}

const MAGIC: u32 = 0xfeed_facf;
const ARM64: u32 = 0x0100_000c;
const PROGRAM: u32 = 2;
const HEADER: usize = 32;
const LC_SEGMENT_64: u32 = 0x19;
const LC_LOAD_DYLIB: u32 = 0xc;
/// The size of a segment command without its sections, and of one section.
const SEGMENT: usize = 72;
const SECTION: usize = 80;
/// Sections of these kinds have no bytes in the file.
const ZERO_FILLED: [u32; 3] = [0x1, 0xc, 0x12];

fn word(file: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*file.get(at..)?.first_chunk()?))
}

fn size(file: &[u8], at: usize) -> Option<usize> {
    usize::try_from(word(file, at)?).ok()
}

/// The program `file` with `library` as the last one it needs. The system does not start a program without all of
/// them. Nothing else changes, and nothing moves: the command goes into the unused space behind the others.
/// The signature is no longer valid then.
///
/// # Errors
/// When this is no such program, or there is no room. `file` is as it was then.
pub fn add_library(file: &mut [u8], library: &str) -> Result<(), ProgramError> {
    let is_program = word(file, 0) == Some(MAGIC)
        && word(file, 4) == Some(ARM64)
        && word(file, 12) == Some(PROGRAM);
    if !is_program {
        return Err(ProgramError::Kind);
    }
    let (end, first) = layout(file).ok_or(ProgramError::Damaged)?;
    let command = command(library);
    let free = file.get(end..first).ok_or(ProgramError::Damaged)?;
    let room = free.get(..command.len()).ok_or(ProgramError::Room)?;
    if room.iter().any(|byte| *byte != 0) {
        return Err(ProgramError::Room);
    }
    let count = word(file, 16).ok_or(ProgramError::Damaged)? + 1;
    let length = u32::try_from(end - HEADER + command.len()).map_err(|_| ProgramError::Damaged)?;
    file[end..end + command.len()].copy_from_slice(&command);
    file[16..20].copy_from_slice(&count.to_le_bytes());
    file[20..24].copy_from_slice(&length.to_le_bytes());
    Ok(())
}

/// Where the commands end, and where the first section begins.
fn layout(file: &[u8]) -> Option<(usize, usize)> {
    let end = HEADER.checked_add(size(file, 20)?)?;
    let mut first = file.len();
    let mut at = HEADER;
    for _ in 0..word(file, 16)? {
        let length = size(file, at + 4)?;
        if length < 8 || at + length > end {
            return None;
        }
        if word(file, at)? == LC_SEGMENT_64 {
            for index in 0..size(file, at + 64)? {
                let section = at + SEGMENT + index * SECTION;
                if section + SECTION > at + length {
                    return None;
                }
                let offset = size(file, section + 48)?;
                let is_empty = ZERO_FILLED.contains(&(word(file, section + 64)? & 0xff));
                if offset != 0 && !is_empty {
                    first = first.min(offset);
                }
            }
        }
        at += length;
    }
    (at == end && end <= first).then_some((end, first))
}

fn command(library: &str) -> Vec<u8> {
    const NAME: usize = 24;
    let mut command = Vec::new();
    // The name ends with a zero, and the command at a multiple of eight.
    let length = (NAME + library.len() + 1).next_multiple_of(8);
    let length_word = u32::try_from(length).expect("the name of a library is short");
    // Its time is the one that the linker writes, and both versions say that any will do.
    for word in [LC_LOAD_DYLIB, length_word, 24, 2, 0, 0] {
        command.extend(word.to_le_bytes());
    }
    command.extend(library.as_bytes());
    command.resize(length, 0);
    command
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A program with one section at 512, and as many bytes of other commands as asked for.
    pub(crate) fn program(other: usize) -> Vec<u8> {
        let mut file = vec![0; 600];
        let mut put = |at: usize, word: u32| file[at..at + 4].copy_from_slice(&word.to_le_bytes());
        let segment = SEGMENT + 2 * SECTION;
        let number = |number: usize| u32::try_from(number).unwrap();
        for (at, word) in [(0, MAGIC), (4, ARM64), (12, PROGRAM), (16, 2)] {
            put(at, word);
        }
        put(20, number(segment + other));
        put(HEADER, LC_SEGMENT_64);
        put(HEADER + 4, number(segment));
        put(HEADER + 64, 2);
        // One without bytes in the file, whose offset means nothing.
        put(HEADER + SEGMENT + 48, 40);
        put(HEADER + SEGMENT + 64, 1);
        put(HEADER + SEGMENT + SECTION + 48, 512);
        put(HEADER + segment, 0x1b);
        put(HEADER + segment + 4, number(other));
        file[512..].fill(0xaa);
        file
    }

    #[test]
    fn the_library_is_the_last_one_and_nothing_else_changes() {
        let before = program(24);
        let mut file = before.clone();
        add_library(&mut file, "@executable_path/../Frameworks/g.dylib").unwrap();
        let end = HEADER + SEGMENT + 2 * SECTION + 24;
        assert_eq!(word(&file, 16), Some(3));
        assert_eq!(word(&file, end), Some(LC_LOAD_DYLIB));
        let length = size(&file, end + 4).unwrap();
        assert_eq!(size(&file, 20), Some(end - HEADER + length));
        assert_eq!(length % 8, 0);
        let name = &file[end + 24..end + length];
        assert!(name.starts_with(b"@executable_path/../Frameworks/g.dylib\0"));
        assert_eq!(file[..16], before[..16]);
        assert_eq!(file[24..end], before[24..end]);
        assert_eq!(file[end + length..], before[end + length..]);
    }

    #[test]
    fn without_room_the_file_stays_as_it_was() {
        let free = 512 - HEADER - SEGMENT - 2 * SECTION;
        let mut full = program(free - 32);
        let before = full.clone();
        assert_eq!(add_library(&mut full, "12345678"), Err(ProgramError::Room));
        assert_eq!(full, before);
        assert_eq!(add_library(&mut full, "1234567"), Ok(()));
        // Something that no command names is there.
        let mut used = program(24);
        used[HEADER + SEGMENT + 2 * SECTION + 24 + 5] = 1;
        assert_eq!(add_library(&mut used, "x"), Err(ProgramError::Room));
    }

    #[test]
    fn anything_else_is_refused() {
        for length in 0..HEADER {
            let short = add_library(&mut program(24)[..length], "x");
            assert!(short.is_err(), "{length}");
        }
        for (at, word, error) in [
            (0, 0xcafe_babe, ProgramError::Kind),
            (4, 0x0100_0007, ProgramError::Kind),
            // A library.
            (12, 6, ProgramError::Kind),
            (16, 9, ProgramError::Damaged),
            (20, 0xffff_ffff, ProgramError::Damaged),
            (HEADER + 4, 0, ProgramError::Damaged),
            (HEADER + 64, 0xffff, ProgramError::Damaged),
            (HEADER + SEGMENT + SECTION + 48, 8, ProgramError::Damaged),
        ] {
            let mut file = program(24);
            file[at..at + 4].copy_from_slice(&u32::to_le_bytes(word));
            assert_eq!(add_library(&mut file, "x"), Err(error), "{at} {word:x}");
        }
    }
}
