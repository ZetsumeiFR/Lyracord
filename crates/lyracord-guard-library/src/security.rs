//! What the guard uses of the keychain functions of macOS.

use std::ffi::c_char;

use crate::cf::Raw;

pub type Status = i32;
pub const SUCCESS: Status = 0;
pub const NOT_FOUND: Status = -25300;
pub const DUPLICATE: Status = -25299;
pub const NO_ACCESS: Status = -25243;
pub const NOT_AVAILABLE: Status = -25291;
pub const NO_ENTITLEMENT: Status = -34018;
pub const WRONG_PARAMETER: Status = -50;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    pub static kSecClass: Raw;
    pub static kSecClassGenericPassword: Raw;
    pub static kSecAttrService: Raw;
    pub static kSecAttrAccount: Raw;
    pub static kSecAttrAccessGroup: Raw;
    pub static kSecUseDataProtectionKeychain: Raw;
    pub static kSecReturnData: Raw;
    pub static kSecReturnAttributes: Raw;
    pub static kSecValueData: Raw;
    pub static kSecAttrAccessible: Raw;
    pub static kSecAttrLabel: Raw;
    pub static kSecAttrDescription: Raw;
    pub static kSecAttrComment: Raw;
    pub static kSecUseKeychain: Raw;
    pub static kSecMatchSearchList: Raw;
    pub static kSecMatchLimit: Raw;
    pub static kSecMatchLimitAll: Raw;
    pub static kCFBooleanTrue: Raw;
    pub fn SecItemAdd(request: Raw, result: *mut Raw) -> Status;
    pub fn SecItemCopyMatching(request: Raw, result: *mut Raw) -> Status;
    pub fn SecItemUpdate(request: Raw, changes: Raw) -> Status;
    pub fn SecItemDelete(request: Raw) -> Status;
    pub fn SecKeychainOpen(path: *const c_char, keychain: *mut Raw) -> Status;
    pub fn SecKeychainSetUserInteractionAllowed(allowed: u8) -> Status;
    // Of these only the addresses are used.
    pub fn SecKeychainFindGenericPassword() -> Status;
    pub fn SecKeychainFindInternetPassword() -> Status;
    pub fn SecKeychainSearchCreateFromAttributes() -> Status;
    pub fn SecKeychainItemCopyFromPersistentReference() -> Status;
    pub fn SecKeychainAddGenericPassword() -> Status;
    pub fn SecKeychainAddInternetPassword() -> Status;
    pub fn SecKeychainItemCreateFromContent() -> Status;
    pub fn SecKeychainItemModifyContent() -> Status;
    pub fn SecKeychainItemModifyAttributesAndData() -> Status;
    pub fn SecKeychainItemDelete() -> Status;
}
