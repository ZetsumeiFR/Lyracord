use std::time::Instant;

use crate::clock::Ticking;
use lyracord_api::{Host, LogLevel, SettingValue};
use wasmtime::{
    Error, StoreContextMut, StoreLimits, Trap,
    component::{Linker, WasmList, WasmStr},
};

scoped_tls_hkt::scoped_thread_local!(static CURRENT: for<'a> &'a dyn Host);

pub(crate) struct State {
    pub limits: StoreLimits,
    pub deadline: Instant,
    /// From before the first step of a call until after its last.
    pub ticking: Option<Ticking>,
}

pub(crate) fn with<T>(host: &dyn Host, f: impl FnOnce() -> T) -> T {
    CURRENT.set(host, f)
}

/// Logged in place of a line that is over the transfer limit.
const LONG_LINE: &str = "(a line over 64 KiB was left out)";
pub(crate) const TRANSFER: usize = 64 * 1024;
/// Charges for work on at most [`TRANSFER`] bytes, which the caller has checked.
pub(crate) fn charge(store: &mut StoreContextMut<'_, State>, bytes: usize) -> wasmtime::Result<()> {
    if Instant::now() >= store.data().deadline {
        return Err(Trap::Interrupt.into());
    }
    let remaining = store
        .get_fuel()?
        .checked_sub(100 + bytes as u64)
        .ok_or(Trap::OutOfFuel)?;
    store.set_fuel(remaining)
}

fn host<T>(f: impl FnOnce(&dyn Host) -> T) -> wasmtime::Result<T> {
    if CURRENT.is_set() {
        Ok(CURRENT.with(f))
    } else {
        Err(Error::msg("host unavailable during validation"))
    }
}

/// Copies a text and, for `storage-set`, a value out of the guest. `None` when they are over the
/// limit together; then nothing was copied.
fn take(
    store: &mut StoreContextMut<'_, State>,
    text: &WasmStr,
    value: Option<&WasmList<u8>>,
) -> wasmtime::Result<Option<(String, Vec<u8>)>> {
    // Reading a UTF-8 text only borrows it from the guest's memory; a UTF-16 one is converted.
    // The size of that memory bounds the work, some 15 ms at worst in a release build. The clock is checked right after, and a refused call costs as much as the largest allowed one.
    charge(store, 0)?;
    let text = text.to_str(&*store)?;
    let bytes = text.len() + value.map_or(0, WasmList::len);
    if bytes > TRANSFER {
        charge(store, TRANSFER)?;
        return Ok(None);
    }
    let text = text.into_owned();
    charge(store, bytes)?;
    let value = value.map_or_else(Vec::new, |list| list.as_le_slice(&*store).to_vec());
    Ok(Some((text, value)))
}

pub(crate) fn link(linker: &mut Linker<State>) -> wasmtime::Result<()> {
    let mut imports = linker.instance("lyracord:plugin/host@1.0.0")?;
    imports.func_wrap("log", |mut store, (line,): (WasmStr,)| {
        let line = take(&mut store, &line, None)?;
        let line = line.as_ref().map_or(LONG_LINE, |(line, _)| line.as_str());
        host(|h| h.log(LogLevel::Info, line))?;
        charge(&mut store, 0)
    })?;
    imports.func_wrap("setting", |mut store, (key,): (WasmStr,)| {
        let key = take(&mut store, &key, None)?.and_then(|(key, _)| key.parse().ok());
        let value = match key {
            Some(key) => host(|h| h.setting(&key).ok())?,
            None => None,
        };
        let text = match value {
            Some(SettingValue::Text(s)) if s.len() <= TRANSFER / 6 => {
                serde_json::to_string(&s).ok()
            }
            Some(SettingValue::Bool(b)) => Some(b.to_string()),
            Some(SettingValue::Integer(i)) => Some(i.to_string()),
            _ => None,
        };
        charge(&mut store, text.as_ref().map_or(0, String::len))?;
        Ok((text,))
    })?;
    imports.func_wrap("storage-get", |mut store, (key,): (WasmStr,)| {
        let result = match take(&mut store, &key, None)? {
            Some((key, _)) => host(|h| h.storage_get(&key))?.map_err(|_| ()),
            None => Err(()),
        };
        // Only a file changed from outside can hold more than a guest could store.
        let result = result.and_then(|value| match value {
            Some(value) if value.len() > TRANSFER => Err(()),
            value => Ok(value),
        });
        let bytes = result.as_ref().ok().and_then(Option::as_ref);
        charge(&mut store, bytes.map_or(0, Vec::len))?;
        Ok((result,))
    })?;
    imports.func_wrap(
        "storage-set",
        |mut store, (key, value): (WasmStr, WasmList<u8>)| {
            let result = match take(&mut store, &key, Some(&value))? {
                Some((key, value)) => host(|h| h.storage_set(&key, &value))?.map_err(|_| ()),
                None => Err(()),
            };
            charge(&mut store, 0)?;
            Ok((result,))
        },
    )?;
    imports.func_wrap("storage-remove", |mut store, (key,): (WasmStr,)| {
        let result = match take(&mut store, &key, None)? {
            Some((key, _)) => host(|h| h.storage_remove(&key))?.map_err(|_| ()),
            None => Err(()),
        };
        charge(&mut store, 0)?;
        Ok((result,))
    })?;
    Ok(())
}
