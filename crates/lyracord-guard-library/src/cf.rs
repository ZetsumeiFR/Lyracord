//! The few functions of Core Foundation that the guard needs.

use std::ffi::{c_char, c_void};
use std::marker::PhantomData;
use std::ptr;

pub type Raw = *const c_void;
type Index = isize;

const UTF8: u32 = 0x0800_0100;

unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    static kCFTypeArrayCallBacks: c_void;
    fn CFRelease(object: Raw);
    fn CFEqual(one: Raw, other: Raw) -> u8;
    fn CFGetTypeID(object: Raw) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFDataGetTypeID() -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFArrayGetTypeID() -> usize;
    fn CFBooleanGetValue(object: Raw) -> u8;
    fn CFStringGetLength(text: Raw) -> Index;
    fn CFStringGetMaximumSizeForEncoding(length: Index, encoding: u32) -> Index;
    fn CFStringGetCString(text: Raw, buffer: *mut c_char, size: Index, encoding: u32) -> u8;
    fn CFStringCreateWithBytes(
        allocator: Raw,
        bytes: *const u8,
        length: Index,
        encoding: u32,
        external: u8,
    ) -> Raw;
    fn CFDataCreate(allocator: Raw, bytes: *const u8, length: Index) -> Raw;
    fn CFDataGetLength(data: Raw) -> Index;
    fn CFDataGetBytePtr(data: Raw) -> *const u8;
    fn CFDictionaryCreate(
        allocator: Raw,
        keys: *const Raw,
        values: *const Raw,
        count: Index,
        key_functions: Raw,
        value_functions: Raw,
    ) -> Raw;
    fn CFDictionaryGetCount(dictionary: Raw) -> Index;
    fn CFDictionaryGetKeysAndValues(dictionary: Raw, keys: *mut Raw, values: *mut Raw);
    fn CFArrayCreate(allocator: Raw, items: *const Raw, count: Index, functions: Raw) -> Raw;
    fn CFArrayGetCount(array: Raw) -> Index;
    fn CFArrayGetValueAtIndex(array: Raw, index: Index) -> Raw;
    fn CFBundleGetMainBundle() -> Raw;
    fn CFBundleGetValueForInfoDictionaryKey(bundle: Raw, key: Raw) -> Raw;
}

fn length(length: usize) -> Index {
    Index::try_from(length).expect("nothing in memory is longer")
}

/// An object that belongs to this value.
pub struct Cf(Raw);

impl Drop for Cf {
    fn drop(&mut self) {
        // SAFETY: the one reference that this value owns.
        unsafe { CFRelease(self.0) }
    }
}

impl Cf {
    /// # Safety
    /// The object is valid, and the caller gives its reference away.
    pub unsafe fn own(object: Raw) -> Option<Self> {
        (!object.is_null()).then_some(Self(object))
    }

    pub fn text(text: &str) -> Option<Self> {
        // SAFETY: the bytes are read during the call only.
        unsafe {
            let length = length(text.len());
            Self::own(CFStringCreateWithBytes(
                ptr::null(),
                text.as_ptr(),
                length,
                UTF8,
                0,
            ))
        }
    }

    pub fn data(bytes: &[u8]) -> Option<Self> {
        // SAFETY: as above.
        unsafe {
            Self::own(CFDataCreate(
                ptr::null(),
                bytes.as_ptr(),
                length(bytes.len()),
            ))
        }
    }

    pub fn dictionary(entries: &[(Raw, Raw)]) -> Option<Self> {
        let (keys, values): (Vec<_>, Vec<_>) = entries.iter().copied().unzip();
        // SAFETY: both lists have this length, and the dictionary keeps its own references.
        unsafe {
            Self::own(CFDictionaryCreate(
                ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                length(keys.len()),
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            ))
        }
    }

    pub fn array(items: &[Raw]) -> Option<Self> {
        // SAFETY: as above.
        unsafe {
            let functions = &raw const kCFTypeArrayCallBacks;
            Self::own(CFArrayCreate(
                ptr::null(),
                items.as_ptr(),
                length(items.len()),
                functions,
            ))
        }
    }

    pub fn raw(&self) -> Raw {
        self.0
    }

    pub fn as_ref(&self) -> CfRef<'_> {
        CfRef(self.0, PhantomData)
    }
}

/// An object that lives at least as long as `'a`.
#[derive(Clone, Copy)]
pub struct CfRef<'a>(Raw, PhantomData<&'a ()>);

impl<'a> CfRef<'a> {
    /// # Safety
    /// The object is valid for as long as the caller uses the result.
    pub unsafe fn borrow(object: Raw) -> Option<Self> {
        (!object.is_null()).then_some(Self(object, PhantomData))
    }

    pub fn raw(self) -> Raw {
        self.0
    }

    fn is(self, kind: unsafe extern "C" fn() -> usize) -> bool {
        // SAFETY: the object is valid.
        unsafe { CFGetTypeID(self.0) == kind() }
    }

    /// # Safety
    /// `other` is a valid object.
    pub unsafe fn equals(self, other: Raw) -> bool {
        // SAFETY: both are valid.
        unsafe { CFEqual(self.0, other) != 0 }
    }

    pub fn is_data(self) -> bool {
        self.is(CFDataGetTypeID)
    }

    pub fn flag(self) -> Option<bool> {
        // SAFETY: only asked when it is one.
        self.is(CFBooleanGetTypeID)
            .then(|| unsafe { CFBooleanGetValue(self.0) != 0 })
    }

    /// Ends at a zero character, which no name of the client has.
    pub fn text(self) -> Option<String> {
        if !self.is(CFStringGetTypeID) {
            return None;
        }
        // SAFETY: the buffer has the size that is passed, and is zeroed.
        let mut bytes = unsafe {
            let size = CFStringGetMaximumSizeForEncoding(CFStringGetLength(self.0), UTF8) + 1;
            let mut bytes = vec![0_u8; usize::try_from(size).ok()?];
            let written = CFStringGetCString(self.0, bytes.as_mut_ptr().cast(), size, UTF8);
            (written != 0).then_some(bytes)?
        };
        let end = bytes.iter().position(|byte| *byte == 0)?;
        bytes.truncate(end);
        String::from_utf8(bytes).ok()
    }

    pub fn bytes(self) -> Option<&'a [u8]> {
        if !self.is_data() {
            return None;
        }
        // SAFETY: the data lives as long as `'a`, and nobody changes it.
        unsafe {
            let length = usize::try_from(CFDataGetLength(self.0)).ok()?;
            let bytes = CFDataGetBytePtr(self.0);
            Some(if length == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(bytes, length)
            })
        }
    }

    pub fn entries(self) -> Option<Vec<(Self, Self)>> {
        if !self.is(CFDictionaryGetTypeID) {
            return None;
        }
        // SAFETY: both lists have room for every entry.
        let (keys, values) = unsafe {
            let count = usize::try_from(CFDictionaryGetCount(self.0)).ok()?;
            let mut keys = vec![ptr::null(); count];
            let mut values = vec![ptr::null(); count];
            CFDictionaryGetKeysAndValues(self.0, keys.as_mut_ptr(), values.as_mut_ptr());
            (keys, values)
        };
        keys.into_iter()
            .zip(values)
            // SAFETY: the dictionary holds them.
            .map(|(key, value)| unsafe { Some((Self::borrow(key)?, Self::borrow(value)?)) })
            .collect()
    }

    /// The value of a dictionary under this text.
    pub fn get(self, key: &str) -> Option<Self> {
        let key = Cf::text(key)?;
        // SAFETY: the key is valid.
        self.find(key.raw())
    }

    /// The value of a dictionary under this key, which is a valid object.
    pub fn find(self, key: Raw) -> Option<Self> {
        let entries = self.entries()?;
        entries
            .into_iter()
            // SAFETY: as said.
            .find(|(known, _)| unsafe { known.equals(key) })
            .map(|(_, value)| value)
    }

    pub fn items(self) -> Option<Vec<Self>> {
        if !self.is(CFArrayGetTypeID) {
            return None;
        }
        // SAFETY: each index is below the count, and the array holds the items.
        unsafe {
            (0..CFArrayGetCount(self.0))
                .map(|index| Self::borrow(CFArrayGetValueAtIndex(self.0, index)))
                .collect()
        }
    }
}

/// An entry of the `Info.plist` of this program, which the system keeps for as long as the process lives.
pub fn main_bundle_entry(key: &str) -> Option<CfRef<'static>> {
    let key = Cf::text(key)?;
    // SAFETY: the bundle and its entries are never released.
    unsafe {
        let bundle = CfRef::borrow(CFBundleGetMainBundle())?;
        CfRef::borrow(CFBundleGetValueForInfoDictionaryKey(
            bundle.raw(),
            key.raw(),
        ))
    }
}
