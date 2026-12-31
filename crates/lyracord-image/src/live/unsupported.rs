use crate::error::{Error, Result};

pub(crate) unsafe fn main_program() -> Result<super::Program> {
    Err(Error::Unsupported("the running program on this system"))
}

pub(super) fn copy(_address: u64, _length: usize) -> Result<Box<[u8]>> {
    Err(Error::Unsupported("the running program on this system"))
}
