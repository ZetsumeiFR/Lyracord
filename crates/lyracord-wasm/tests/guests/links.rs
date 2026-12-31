use super::guests;
use std::{fs, io, path::Path};
fn rejects_matching_link(link: impl FnOnce(&Path, &Path) -> io::Result<()>) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("plugins");
    guests::write(&dir, "guest", ("@ENABLE@", ""));
    let file = dir.join("guest/plugin.wasm");
    let other = tmp.path().join("same-bytes");
    fs::rename(&file, &other).unwrap();
    link(&other, &file).unwrap();
    let result = guests::sandbox().discover(dir).unwrap().recv().unwrap().1;
    assert!(matches!(result, Err(lyracord_wasm::SandboxError::File)));
}
#[test]
fn matching_symbolic_link_is_refused() {
    rejects_matching_link(|a, b| std::os::unix::fs::symlink(a, b));
}
#[test]
fn matching_hard_link_is_refused() {
    rejects_matching_link(|a, b| fs::hard_link(a, b));
}
