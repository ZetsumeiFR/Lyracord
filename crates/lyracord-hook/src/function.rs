use std::fmt::Debug;

mod sealed {
    pub trait Sealed {}
}

/// A function pointer type that can be hooked: `extern "C" fn` or `unsafe extern "C" fn` with up
/// to twelve arguments.
///
/// Only the `"C"` ABI is accepted, never `"C-unwind"` or Rust's own ABI. No unwind may reach the end
/// of a detour. A panic raised in the detour itself aborts the process there; one that comes out of
/// the original has to be stopped before, by calling the original through
/// [`abort_on_unwind`](crate::abort_on_unwind). See "Unwinding" in the
/// [crate documentation](crate#unwinding).
///
/// A target compiled with Rust's own ABI has no fixed calling convention. It may only be given a
/// type of this trait after its real use of registers, stack and return value was proven on the
/// pinned build, and again on every new one.
pub trait Function: Copy + sealed::Sealed {
    /// The type through which the original is called: the same signature as `extern "C-unwind"`,
    /// so that the compiler does not assume that the original never unwinds and
    /// [`abort_on_unwind`](crate::abort_on_unwind) can stop it.
    type Original: Copy + Debug + Send + Sync;

    /// The address of the function's first instruction.
    fn address(self) -> usize;

    /// The function at `address`.
    ///
    /// # Safety
    ///
    /// `address` must be the entry of code that follows this type's signature and calling
    /// convention for as long as the result is called.
    unsafe fn from_address(address: usize) -> Self;

    /// The original of a hooked function, at `address`.
    ///
    /// # Safety
    ///
    /// As for [`Function::from_address`], except that the code may unwind.
    unsafe fn original_at(address: usize) -> Self::Original;
}

macro_rules! function {
    ($($argument:ident),*) => {
        function!(@one
            extern "C" fn($($argument),*) -> R,
            extern "C-unwind" fn($($argument),*) -> R;
            $($argument),*);
        function!(@one
            unsafe extern "C" fn($($argument),*) -> R,
            unsafe extern "C-unwind" fn($($argument),*) -> R;
            $($argument),*);
    };
    (@one $pointer:ty, $original:ty; $($argument:ident),*) => {
        impl<R, $($argument),*> sealed::Sealed for $pointer {}

        impl<R, $($argument),*> Function for $pointer {
            type Original = $original;

            fn address(self) -> usize {
                self as usize
            }

            unsafe fn from_address(address: usize) -> Self {
                // SAFETY: a function pointer is an address; the caller guarantees the code there
                // has this signature.
                unsafe { core::mem::transmute::<usize, Self>(address) }
            }

            unsafe fn original_at(address: usize) -> Self::Original {
                // SAFETY: as above; `"C-unwind"` is the calling convention of `"C"`.
                unsafe { core::mem::transmute::<usize, Self::Original>(address) }
            }
        }
    };
}

function!();
function!(A);
function!(A, B);
function!(A, B, C);
function!(A, B, C, D);
function!(A, B, C, D, E);
function!(A, B, C, D, E, F);
function!(A, B, C, D, E, F, G);
function!(A, B, C, D, E, F, G, H);
function!(A, B, C, D, E, F, G, H, I);
function!(A, B, C, D, E, F, G, H, I, J);
function!(A, B, C, D, E, F, G, H, I, J, K);
function!(A, B, C, D, E, F, G, H, I, J, K, L);
