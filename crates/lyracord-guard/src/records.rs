//! How a new copy gets the sign-in of the old one.
//!
//! macOS lets only the program that made a record read it, and a new copy is another program to it. Asking would
//! show a dialog for the password of the keychain at every update. So no copy ever asks for what another one made:
//! each has names of its own, and the launcher connects the two programs with a pipe:
//!
//! ```text
//! old program, LYRACORD_TASK=give  ->  new program, LYRACORD_TASK=take
//! then, once the new copy is in place: old program, LYRACORD_TASK=forget
//! ```
//!
//! Each ends before the client's code begins. Nothing is written to a file, and the launcher does not see it. If
//! something goes wrong, the new copy has no record, and the client asks for a sign-in.

use std::io::{self, ErrorKind, Read, Write};

/// What [`TASK`](crate::TASK) can hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    /// Only see whether the client could start.
    Check,
    /// Write every record of this copy to the standard output.
    Give,
    /// Store what comes from the standard input.
    Take,
    /// Delete every record of this copy.
    Forget,
}

impl Task {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "check" => Some(Self::Check),
            "give" => Some(Self::Give),
            "take" => Some(Self::Take),
            "forget" => Some(Self::Forget),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Give => "give",
            Self::Take => "take",
            Self::Forget => "forget",
        }
    }
}

/// Has no `Debug`, so that no message can show the secret.
#[derive(Clone, PartialEq, Eq)]
pub struct Record {
    /// One of [`ENDINGS`](crate::rule::ENDINGS).
    pub ending: String,
    pub account: String,
    pub label: String,
    pub secret: Vec<u8>,
}

const BEGIN: &[u8] = b"lyracord-records-1\n";
const END: &[u8] = b"end\n";
/// The client keeps a few short texts.
const MOST: usize = 256;
const LONGEST: usize = 1024 * 1024;

/// # Errors
/// When they cannot be written, or are more or longer than the client's can be.
pub fn write(records: &[Record], to: &mut impl Write) -> io::Result<()> {
    if records.len() > MOST {
        return Err(ErrorKind::InvalidInput.into());
    }
    to.write_all(BEGIN)?;
    to.write_all(&length(records.len())?)?;
    for record in records {
        let parts: [&[u8]; 4] = [
            record.ending.as_bytes(),
            record.account.as_bytes(),
            record.label.as_bytes(),
            &record.secret,
        ];
        for part in parts {
            if part.len() > LONGEST {
                return Err(ErrorKind::InvalidInput.into());
            }
            to.write_all(&length(part.len())?)?;
            to.write_all(part)?;
        }
    }
    to.write_all(END)?;
    to.flush()
}

fn length(length: usize) -> io::Result<[u8; 4]> {
    let length = u32::try_from(length).map_err(|_| ErrorKind::InvalidInput)?;
    Ok(length.to_be_bytes())
}

/// Everything or nothing: a stream that ends early or goes on is an error.
///
/// # Errors
/// As said, and when it cannot be read.
pub fn read(from: &mut impl Read) -> io::Result<Vec<Record>> {
    expect(from, BEGIN)?;
    let count = number(from, MOST)?;
    let mut records = Vec::new();
    for _ in 0..count {
        records.push(Record {
            ending: text(from)?,
            account: text(from)?,
            label: text(from)?,
            secret: part(from)?,
        });
    }
    expect(from, END)?;
    match from.read(&mut [0])? {
        0 => Ok(records),
        _ => Err(ErrorKind::InvalidData.into()),
    }
}

fn expect(from: &mut impl Read, expected: &[u8]) -> io::Result<()> {
    let mut found = vec![0; expected.len()];
    from.read_exact(&mut found)?;
    if found == expected {
        Ok(())
    } else {
        Err(ErrorKind::InvalidData.into())
    }
}

fn number(from: &mut impl Read, most: usize) -> io::Result<usize> {
    let mut bytes = [0; 4];
    from.read_exact(&mut bytes)?;
    usize::try_from(u32::from_be_bytes(bytes))
        .ok()
        .filter(|number| *number <= most)
        .ok_or_else(|| ErrorKind::InvalidData.into())
}

fn part(from: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; number(from, LONGEST)?];
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn text(from: &mut impl Read) -> io::Result<String> {
    String::from_utf8(part(from)?).map_err(|_| ErrorKind::InvalidData.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(account: &str, secret: &[u8]) -> Record {
        Record {
            ending: "integrated".to_owned(),
            account: account.to_owned(),
            label: "Discord sign-in".to_owned(),
            secret: secret.to_vec(),
        }
    }

    fn written(records: &[Record]) -> Vec<u8> {
        let mut bytes = Vec::new();
        write(records, &mut bytes).unwrap();
        bytes
    }

    #[test]
    fn records_arrive_as_they_were() {
        let secret: Vec<u8> = (0..=255).collect();
        for records in [vec![], vec![record("é/token", &secret), record("", b"")]] {
            assert!(read(&mut written(&records).as_slice()).unwrap() == records);
        }
    }

    #[test]
    fn a_part_of_the_records_is_no_records() {
        let bytes = written(&[record("a", b"one"), record("b", b"two")]);
        for length in 0..bytes.len() {
            assert!(read(&mut &bytes[..length]).is_err(), "{length}");
        }
        let longer = [bytes.as_slice(), b"x"].concat();
        assert!(read(&mut longer.as_slice()).is_err());
    }

    #[test]
    fn impossible_lengths_are_refused_before_they_cost_memory() {
        let mut bytes = written(&[record("a", b"one")]);
        let length = BEGIN.len() + 4;
        bytes[length..length + 4].fill(0xff);
        assert!(read(&mut bytes.as_slice()).is_err());
        let many = vec![record("a", b""); MOST + 1];
        assert!(write(&many, &mut Vec::new()).is_err());
    }

    #[test]
    fn tasks_have_names() {
        for task in [Task::Check, Task::Give, Task::Take, Task::Forget] {
            assert_eq!(Task::parse(task.as_str()), Some(task));
        }
        assert_eq!(Task::parse(""), None);
    }
}
