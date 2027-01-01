//! In the place of the keychain functions.
//!
//! A request that passes is built anew from the parts that `lyracord_guard::rule` knows, with the name of a record of
//! this copy. It also names the user's keychain: in the client, `HOME` is another folder, and macOS would look there.

use std::ffi::{CString, c_void};
use std::os::unix::ffi::OsStrExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::ptr;
use std::sync::OnceLock;

use lyracord_guard::rule::{Call, Key, Refusal, Value, may_change, own_name};

#[cfg(feature = "qa")]
use crate::cf;
use crate::cf::{Cf, CfRef, Raw};
use crate::security::*;
use crate::start::code;

type Find = unsafe extern "C" fn(Raw, *mut Raw) -> Status;
type Update = unsafe extern "C" fn(Raw, Raw) -> Status;
type Delete = unsafe extern "C" fn(Raw) -> Status;
/// It is called with more arguments, which it does not look at.
type Old = unsafe extern "C" fn() -> Status;

replace! {
    ADD: Find = add => SecItemAdd;
    FIND: Find = find => SecItemCopyMatching;
    UPDATE: Update = update => SecItemUpdate;
    DELETE: Delete = delete => SecItemDelete;
    // The older functions. The client has them only in its web framework, which looks for a key that belongs to
    // every browser built like it.
    FIND_GENERIC: Old = nothing_there => SecKeychainFindGenericPassword;
    FIND_INTERNET: Old = nothing_there => SecKeychainFindInternetPassword;
    SEARCH: Old = nothing_there => SecKeychainSearchCreateFromAttributes;
    FROM_REFERENCE: Old = nothing_there => SecKeychainItemCopyFromPersistentReference;
    ADD_GENERIC: Old = no_access => SecKeychainAddGenericPassword;
    ADD_INTERNET: Old = no_access => SecKeychainAddInternetPassword;
    CREATE: Old = no_access => SecKeychainItemCreateFromContent;
    MODIFY: Old = no_access => SecKeychainItemModifyContent;
    MODIFY_ALL: Old = no_access => SecKeychainItemModifyAttributesAndData;
    DELETE_ITEM: Old = no_access => SecKeychainItemDelete;
}

/// Whether the system put these functions in place. It does not when a program may not be changed that way.
pub fn is_replaced() -> bool {
    #[cfg(feature = "qa")]
    if std::env::var_os(lyracord_guard::QA_REFUSE).is_some() {
        return false;
    }
    let pairs = [
        (c"SecItemAdd", add as Find as *const c_void),
        (c"SecItemCopyMatching", find as Find as *const c_void),
        (c"SecItemUpdate", update as Update as *const c_void),
        (c"SecItemDelete", delete as Delete as *const c_void),
    ];
    pairs.into_iter().all(|(name, own)| {
        // SAFETY: only looks a name up, as any other library of this process does.
        let found = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
        ptr::eq(found, own)
    })
}

extern "C" fn nothing_there() -> Status {
    NOT_FOUND
}

extern "C" fn no_access() -> Status {
    NO_ACCESS
}

unsafe extern "C" fn add(request: Raw, result: *mut Raw) -> Status {
    answer(|| {
        let request = rebuild(Call::Add, request)?;
        // SAFETY: the request is valid, and `result` is as the caller gave it.
        Ok(unsafe { SecItemAdd(request.raw(), result) })
    })
}

unsafe extern "C" fn find(request: Raw, result: *mut Raw) -> Status {
    answer(|| {
        let request = rebuild(Call::Find, request)?;
        // SAFETY: as above.
        Ok(unsafe { SecItemCopyMatching(request.raw(), result) })
    })
}

unsafe extern "C" fn update(request: Raw, changes: Raw) -> Status {
    answer(|| {
        let request = rebuild(Call::Update, request)?;
        // SAFETY: the caller gives a valid object or nothing.
        let changes = unsafe { CfRef::borrow(changes) }.ok_or(WRONG_PARAMETER)?;
        let known = parts(changes)?;
        if !may_change(&known.iter().map(Part::to_rule).collect::<Vec<_>>()) {
            return Err(NO_ACCESS);
        }
        let entries: Vec<_> = known
            .iter()
            .map(|part| (part.name, part.value.raw()))
            .collect();
        let changes = Cf::dictionary(&entries).ok_or(NOT_AVAILABLE)?;
        // SAFETY: as above.
        Ok(unsafe { SecItemUpdate(request.raw(), changes.raw()) })
    })
}

unsafe extern "C" fn delete(request: Raw) -> Status {
    answer(|| {
        let request = rebuild(Call::Delete, request)?;
        // SAFETY: as above.
        Ok(unsafe { SecItemDelete(request.raw()) })
    })
}

/// A panic is a refusal like any other.
fn answer(call: impl FnOnce() -> Result<Status, Status>) -> Status {
    match catch_unwind(AssertUnwindSafe(call)) {
        Ok(Ok(status) | Err(status)) => status,
        Err(_) => NOT_AVAILABLE,
    }
}

/// One entry of a request.
struct Part<'a> {
    key: Option<Key>,
    /// The system's own name of the key.
    name: Raw,
    value: CfRef<'a>,
}

fn known_keys() -> [(Raw, Key); 12] {
    // SAFETY: the system sets these before any code of a program runs, and never changes them.
    unsafe {
        [
            (kSecClass, Key::Class),
            (kSecAttrService, Key::Service),
            (kSecAttrAccount, Key::Account),
            (kSecAttrAccessGroup, Key::AccessGroup),
            (kSecUseDataProtectionKeychain, Key::DataProtection),
            (kSecReturnData, Key::ReturnData),
            (kSecReturnAttributes, Key::ReturnAttributes),
            (kSecValueData, Key::Secret),
            (kSecAttrAccessible, Key::Accessible),
            (kSecAttrLabel, Key::Label),
            (kSecAttrDescription, Key::Description),
            (kSecAttrComment, Key::Comment),
        ]
    }
}

fn parts(request: CfRef<'_>) -> Result<Vec<Part<'_>>, Status> {
    let keys = known_keys();
    let entries = request.entries().ok_or(WRONG_PARAMETER)?;
    let part = |(key, value): (CfRef<'_>, _)| {
        // SAFETY: the keys of the system are valid.
        let known = keys.iter().find(|(name, _)| unsafe { key.equals(*name) });
        Part {
            key: known.map(|(_, key)| *key),
            name: known.map_or(ptr::null(), |(name, _)| *name),
            value,
        }
    };
    Ok(entries.into_iter().map(part).collect())
}

impl Part<'_> {
    fn to_rule(&self) -> (Option<Key>, Value) {
        let value = self.value;
        // SAFETY: the class of the system is valid.
        let is_ordinary =
            self.key == Some(Key::Class) && unsafe { value.equals(kSecClassGenericPassword) };
        let value = if is_ordinary {
            Value::OrdinaryPassword
        } else if let Some(text) = value.text() {
            Value::Text(text)
        } else if let Some(flag) = value.flag() {
            Value::Flag(flag)
        } else if value.is_data() {
            Value::Data
        } else {
            Value::Other
        };
        (self.key, value)
    }
}

/// The request about a record of this copy.
fn rebuild(call: Call, request: Raw) -> Result<Cf, Status> {
    // SAFETY: the caller gives a valid object or nothing.
    let request = unsafe { CfRef::borrow(request) }.ok_or(WRONG_PARAMETER)?;
    let parts = parts(request)?;
    let asked: Vec<_> = parts.iter().map(Part::to_rule).collect();
    let code = own_code().ok_or(NOT_AVAILABLE)?;
    let name = own_name(call, &asked, code).map_err(|refusal| match (refusal, call) {
        (Refusal::Foreign, Call::Add) | (Refusal::Unknown, _) => NO_ACCESS,
        (Refusal::Foreign, _) => NOT_FOUND,
        (Refusal::NoEntitlement, _) => NO_ENTITLEMENT,
    })?;
    let name = Cf::text(&name).ok_or(NOT_AVAILABLE)?;
    let mut entries = vec![];
    for part in &parts {
        match part.key {
            Some(Key::Service) => entries.push((part.name, name.raw())),
            // Only comes as `false` here, which is what happens without it.
            Some(Key::DataProtection) => {}
            _ => entries.push((part.name, part.value.raw())),
        }
    }
    in_keychain(call, entries)
}

/// Lets the request go to the user's keychain, and to no other.
pub fn in_keychain(call: Call, mut entries: Vec<(Raw, Raw)>) -> Result<Cf, Status> {
    let keychain = keychain()?;
    let list = Cf::array(&[keychain.raw()]).ok_or(NOT_AVAILABLE)?;
    // SAFETY: the keys of the system are valid.
    entries.push(unsafe {
        match call {
            Call::Add => (kSecUseKeychain, keychain.raw()),
            Call::Find | Call::Update | Call::Delete => (kSecMatchSearchList, list.raw()),
        }
    });
    Cf::dictionary(&entries).ok_or(NOT_AVAILABLE)
}

pub fn own_code() -> Option<&'static str> {
    static CODE: OnceLock<Option<String>> = OnceLock::new();
    CODE.get_or_init(code).as_deref()
}

fn keychain() -> Result<Cf, Status> {
    let path = path().ok_or(NOT_AVAILABLE)?;
    let path = CString::new(path.as_os_str().as_bytes()).map_err(|_| NOT_AVAILABLE)?;
    let mut keychain = ptr::null();
    // SAFETY: the path is a text, and the result is a place for one object, which is then this value's.
    unsafe {
        match SecKeychainOpen(path.as_ptr(), &raw mut keychain) {
            SUCCESS => Cf::own(keychain).ok_or(NOT_AVAILABLE),
            status => Err(status),
        }
    }
}

#[cfg(feature = "qa")]
fn path() -> Option<PathBuf> {
    let entry = cf::main_bundle_entry(lyracord_guard::settings::ENTRY)?;
    let home = entry
        .get(lyracord_guard::settings::VARIABLES)?
        .get("HOME")?;
    Some(PathBuf::from(home.text()?).join(lyracord_guard::QA_KEYCHAIN))
}

/// The user's keychain, from the system's record of the user and not from `HOME`.
#[cfg(not(feature = "qa"))]
fn path() -> Option<PathBuf> {
    use std::ffi::{CStr, OsStr};

    let mut texts = vec![0; 16 * 1024];
    let mut found: *mut libc::passwd = ptr::null_mut();
    // SAFETY: every place is valid and has the size that is passed, and an all-zero `passwd` is valid. The
    // texts live until the path is made.
    let home = unsafe {
        let mut user: libc::passwd = std::mem::zeroed();
        let failed = libc::getpwuid_r(
            libc::getuid(),
            &raw mut user,
            texts.as_mut_ptr(),
            texts.len(),
            &raw mut found,
        );
        if failed != 0 || found.is_null() || user.pw_dir.is_null() {
            return None;
        }
        CStr::from_ptr(user.pw_dir)
    };
    let home = PathBuf::from(OsStr::from_bytes(home.to_bytes()));
    Some(home.join("Library/Keychains/login.keychain-db"))
}
