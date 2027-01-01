//! The records of this copy, for [`tasks`](crate::tasks).

use std::ptr;

use lyracord_guard::records::Record;
use lyracord_guard::rule::{Call, ENDINGS, name};

use crate::cf::{Cf, CfRef, Raw};
use crate::keychain::{in_keychain, own_code};
use crate::security::*;

/// From now on macOS answers with an error where it would show a dialog.
pub fn never_ask() -> Result<(), Status> {
    // SAFETY: changes this process only.
    check(unsafe { SecKeychainSetUserInteractionAllowed(0) })
}

fn check(status: Status) -> Result<(), Status> {
    if status == SUCCESS {
        Ok(())
    } else {
        Err(status)
    }
}

struct Names {
    service: Cf,
    ending: &'static str,
}

fn names() -> Result<Vec<Names>, Status> {
    let code = own_code().ok_or(NOT_AVAILABLE)?;
    ENDINGS
        .into_iter()
        .map(|ending| {
            let service = Cf::text(&name(code, ending)).ok_or(NOT_AVAILABLE)?;
            Ok(Names { service, ending })
        })
        .collect()
}

fn request(call: Call, service: &Cf, more: &[(Raw, Raw)]) -> Result<Cf, Status> {
    // SAFETY: the keys of the system are valid.
    let mut entries = unsafe {
        vec![
            (kSecClass, kSecClassGenericPassword),
            (kSecAttrService, service.raw()),
        ]
    };
    entries.extend(more);
    in_keychain(call, entries)
}

fn find(request: &Cf) -> Result<Option<Cf>, Status> {
    let mut found = ptr::null();
    // SAFETY: the request is valid, and the result is a place for one object, which is then this value's.
    unsafe {
        match SecItemCopyMatching(request.raw(), &raw mut found) {
            SUCCESS => Cf::own(found).map(Some).ok_or(NOT_AVAILABLE),
            NOT_FOUND => Ok(None),
            status => Err(status),
        }
    }
}

pub fn all() -> Result<Vec<Record>, Status> {
    let mut records = Vec::new();
    for Names { service, ending } in names()? {
        // SAFETY: the keys of the system are valid.
        let every = unsafe {
            [
                (kSecMatchLimit, kSecMatchLimitAll),
                (kSecReturnAttributes, kCFBooleanTrue),
            ]
        };
        let Some(found) = find(&request(Call::Find, &service, &every)?)? else {
            continue;
        };
        for attributes in found.as_ref().items().ok_or(NOT_AVAILABLE)? {
            // SAFETY: as above.
            let (account, label) = unsafe { (kSecAttrAccount, kSecAttrLabel) };
            let text = |key| attributes.find(key).and_then(CfRef::text);
            // The client always sets one.
            let name = attributes.find(account).ok_or(NOT_AVAILABLE)?;
            // SAFETY: as above.
            let secret = unsafe { [(account, name.raw()), (kSecReturnData, kCFBooleanTrue)] };
            let secret = find(&request(Call::Find, &service, &secret)?)?;
            records.push(Record {
                ending: ending.to_owned(),
                account: text(account).ok_or(NOT_AVAILABLE)?,
                label: text(label).unwrap_or_default(),
                secret: secret
                    .as_ref()
                    .and_then(|secret| secret.as_ref().bytes())
                    .ok_or(NOT_AVAILABLE)?
                    .to_vec(),
            });
        }
    }
    Ok(records)
}

pub fn store(record: &Record) -> Result<(), Status> {
    let mut names = names()?.into_iter();
    let known = names.find(|names| names.ending == record.ending);
    let service = known.ok_or(NOT_AVAILABLE)?.service;
    let text = |text: &str| Cf::text(text).ok_or(NOT_AVAILABLE);
    let (account, label) = (text(&record.account)?, text(&record.label)?);
    let secret = Cf::data(&record.secret).ok_or(NOT_AVAILABLE)?;
    // SAFETY: the keys of the system are valid, and so are the requests.
    unsafe {
        let account = (kSecAttrAccount, account.raw());
        let changes = [(kSecAttrLabel, label.raw()), (kSecValueData, secret.raw())];
        let add = request(Call::Add, &service, &[&[account], &changes[..]].concat())?;
        match SecItemAdd(add.raw(), ptr::null_mut()) {
            // From a hand-over that was interrupted.
            DUPLICATE => {
                let known = request(Call::Update, &service, &[account])?;
                let changes = Cf::dictionary(&changes).ok_or(NOT_AVAILABLE)?;
                check(SecItemUpdate(known.raw(), changes.raw()))
            }
            status => check(status),
        }
    }
}

pub fn delete_all() -> Result<(), Status> {
    for Names { service, .. } in names()? {
        // SAFETY: as above.
        let every = unsafe { [(kSecMatchLimit, kSecMatchLimitAll)] };
        let request = request(Call::Delete, &service, &every)?;
        // SAFETY: as above.
        match unsafe { SecItemDelete(request.raw()) } {
            NOT_FOUND => {}
            status => check(status)?,
        }
    }
    Ok(())
}
