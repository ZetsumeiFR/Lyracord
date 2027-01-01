use super::{Account, KEY_LIMIT, QUOTA, Values};
use lyracord_api::PluginId;
use rustix::fs::{Mode, OFlags, openat};
use std::{
    fs,
    fs::File,
    io::{self, BufWriter, Read, Write},
    os::unix::fs::MetadataExt,
    path::Path,
    sync::Arc,
};

pub(super) fn preload(directory: &File, id: &PluginId) -> io::Result<Account> {
    let values: Values = match openat(
        directory,
        id.as_str(),
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map(File::from)
    .map_err(io::Error::from)
    {
        Ok(file) => {
            let meta = file.metadata()?;
            if !meta.is_file() || meta.nlink() != 1 || meta.len() > (8 * QUOTA) as u64 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            serde_json::from_reader(file.take((8 * QUOTA + 1) as u64))?
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Values::new(),
        Err(e) => return Err(e),
    };
    let bytes = values.iter().map(|(k, v)| k.len() + v.len()).sum();
    if bytes > QUOTA || values.len() > KEY_LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(Account {
        values: Arc::new(values),
        bytes,
        lines: Default::default(),
        queued: false,
    })
}

/// A save that was cut off leaves its temporary file. Nobody writes one now: a folder has one owner. No plugin
/// has a name that begins with a dot.
pub(super) fn remove_unfinished(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().as_encoded_bytes().starts_with(b".tmp") {
            // What cannot be removed, such as a folder, only takes space.
            let _ = fs::remove_file(entry.path());
        }
    }
}

pub(super) fn save(dir: &Path, id: &PluginId, values: &Values) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    // Without a buffer, each number is a system call of its own.
    let mut writer = BufWriter::new(file.as_file_mut());
    serde_json::to_writer(&mut writer, values)?;
    writer.flush()?;
    drop(writer);
    file.as_file().sync_all()?;
    file.persist(dir.join(id.as_str()))?;
    File::open(dir)?.sync_all()
}
