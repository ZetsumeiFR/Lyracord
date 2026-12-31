use std::time::Instant;

use lyracord_api::{Host, LogLevel, SettingValue};
use wasmtime::{Error, StoreContextMut, StoreLimits, component::Linker};

scoped_tls_hkt::scoped_thread_local!(static CURRENT: for<'a> &'a dyn Host);

pub(crate) struct State {
    pub limits: StoreLimits,
    pub deadline: Instant,
}

pub(crate) fn with<T>(host: &dyn Host, f: impl FnOnce() -> T) -> T {
    CURRENT.set(host, f)
}

pub(crate) const TRANSFER: usize = 64 * 1024;
pub(crate) fn charge(store: &mut StoreContextMut<'_, State>, bytes: usize) -> wasmtime::Result<()> {
    if Instant::now() >= store.data().deadline || bytes > TRANSFER {
        return Err(Error::msg("guest call limit"));
    }
    let remaining = store
        .get_fuel()?
        .checked_sub(100 + bytes as u64)
        .ok_or_else(|| Error::msg("guest fuel limit"))?;
    store.set_fuel(remaining)
}

fn host<T>(f: impl FnOnce(&dyn Host) -> T) -> wasmtime::Result<T> {
    if CURRENT.is_set() {
        Ok(CURRENT.with(f))
    } else {
        Err(Error::msg("host unavailable during validation"))
    }
}

pub(crate) fn link(linker: &mut Linker<State>) -> wasmtime::Result<()> {
    let mut imports = linker.instance("lyracord:plugin/host@1.0.0")?;
    imports.func_wrap("log", |mut store, (line,): (String,)| {
        charge(&mut store, line.len())?;
        host(|h| h.log(LogLevel::Info, &line))?;
        charge(&mut store, 0)
    })?;
    imports.func_wrap("setting", |mut store, (key,): (String,)| {
        charge(&mut store, key.len())?;
        let value = match key.parse() {
            Ok(key) => host(|h| h.setting(&key).ok())?,
            Err(_) => None,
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
    imports.func_wrap("storage-get", |mut store, (key,): (String,)| {
        charge(&mut store, key.len())?;
        let result = host(|h| h.storage_get(&key))?.map_err(|_| ());
        charge(
            &mut store,
            result
                .as_ref()
                .ok()
                .and_then(Option::as_ref)
                .map_or(0, Vec::len),
        )?;
        Ok((result,))
    })?;
    imports.func_wrap(
        "storage-set",
        |mut store, (key, value): (String, Vec<u8>)| {
            charge(&mut store, key.len() + value.len())?;
            let result = host(|h| h.storage_set(&key, &value))?.map_err(|_| ());
            charge(&mut store, 0)?;
            Ok((result,))
        },
    )?;
    imports.func_wrap("storage-remove", |mut store, (key,): (String,)| {
        charge(&mut store, key.len())?;
        let result = host(|h| h.storage_remove(&key))?.map_err(|_| ());
        charge(&mut store, 0)?;
        Ok((result,))
    })?;
    Ok(())
}
