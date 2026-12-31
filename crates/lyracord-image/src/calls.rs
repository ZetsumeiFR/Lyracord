use crate::code::{self, Branch, ReferenceKind, Stub, Use};
use crate::image::Image;
use crate::layout::Address;

/// A call or a jump that leaves a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Call {
    pub source: Address,
    /// `Call` or `Jump`.
    pub kind: ReferenceKind,
    /// `None` when the slot holds no address of this image: the function is another library's.
    pub target: Option<Address>,
    /// The slot the address is read from, unless the code names the target itself.
    pub slot: Option<Address>,
}

impl Image {
    /// The calls of the function that holds the address, and its jumps to other code. Calls
    /// through a register that was not loaded from a known slot are not listed.
    pub fn calls_from(&self, address: Address) -> Vec<Call> {
        let Some(function) = self.function_at(address) else {
            return Vec::new();
        };
        let mut calls = Vec::new();
        self.scan(function.start.0..function.end.0, &mut |source, target| {
            calls.extend(self.call(Address(source), Address(target)));
        });
        calls.sort_unstable();
        calls
    }

    fn call(&self, source: Address, target: Address) -> Option<Call> {
        let through = |branch: Branch, slot| Call {
            source,
            kind: branch.into(),
            target: self.pointer_at(slot),
            slot: Some(slot),
        };
        match self.usage(source, target)? {
            Use::Direct(branch) => {
                let named = |target| Call {
                    source,
                    kind: branch.into(),
                    target: Some(target),
                    slot: None,
                };
                Some(match self.stub(target) {
                    Some(Stub::Slot(slot)) => through(branch, Address(slot)),
                    Some(Stub::Code(function)) => named(Address(function)),
                    None => named(target),
                })
            }
            Use::Through(branch) => Some(through(branch, target)),
            Use::Address | Use::Load | Use::Read | Use::Write => None,
        }
    }

    /// The linker stub at an address, if there is one.
    pub(crate) fn stub(&self, address: Address) -> Option<Stub> {
        let length = code::stub_length(self.architecture());
        let bytes = self.layout().bytes_from(address.0)?;
        code::stub(
            self.architecture(),
            &bytes[..bytes.len().min(length)],
            address.0,
            &|address| self.is_code(Address(address)),
        )
    }
}
