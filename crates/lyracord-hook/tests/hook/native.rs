//! Compiled C code for the tests: built with the system compiler, measured from its symbol table.

use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};
use std::process::Command;

use object::{Object, ObjectSection, ObjectSymbol, SymbolKind};

/// The C sources of the fixtures.
pub fn source(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Runs a command and fails the test with its output when it does not succeed.
pub fn run(command: &mut Command) -> String {
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("{command:?}: {error}"));
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{command:?}: {}\n{stdout}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    stdout
}

/// The library built from `examples/<name>.rs`, which `cargo test` puts into the `examples` folder
/// of the profile this test binary belongs to.
pub fn example(name: &str) -> PathBuf {
    let exe = std::env::current_exe().expect("the test binary path");
    let extension = if cfg!(target_os = "macos") {
        "dylib"
    } else {
        "so"
    };
    let file = format!("lib{name}.{extension}");
    exe.ancestors()
        .map(|folder| folder.join("examples").join(&file))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("{file} was built above {}", exe.display()))
}

/// The address of `name` in the library at `path`, which stays loaded.
pub fn load(path: &Path, name: &CStr) -> usize {
    let file = CString::new(path.as_os_str().as_encoded_bytes()).expect("no NUL in the path");
    // SAFETY: the test libraries are our own; their initializers do nothing in this process.
    let handle = unsafe { libc::dlopen(file.as_ptr(), libc::RTLD_NOW) };
    assert!(!handle.is_null(), "dlopen: {:?}", unsafe {
        CStr::from_ptr(libc::dlerror())
    });
    // SAFETY: the handle is open and `name` is NUL-terminated.
    let address = unsafe { libc::dlsym(handle, name.as_ptr()) };
    assert!(!address.is_null(), "{name:?} is exported");
    address.addr()
}

/// Compiles `source` with `cc -O2` and the landing-pad flags of the platform.
pub fn compile(source: &Path, output: &Path, extra: &[&str]) {
    #[cfg(target_os = "linux")]
    let protection = "-fcf-protection=full";
    #[cfg(target_os = "macos")]
    let protection = "-mbranch-protection=standard";
    run(Command::new("cc")
        .args(["-O2", protection])
        .args(extra)
        .arg("-o")
        .arg(output)
        .arg(source));
}

/// The length of the function `name` in the binary at `path`: the ELF symbol size, or on Mach-O,
/// which records no sizes, the distance to the next symbol or the end of its section.
pub fn function_len(path: &Path, name: &str) -> usize {
    let data = std::fs::read(path).expect("the binary is readable");
    let file = object::File::parse(&*data).expect("the binary parses");
    let mangled = if cfg!(target_os = "macos") {
        format!("_{name}")
    } else {
        name.to_owned()
    };
    let symbol = file
        .symbols()
        .find(|symbol| symbol.name() == Ok(mangled.as_str()))
        .unwrap_or_else(|| panic!("{name} is in the symbol table"));
    if symbol.size() > 0 {
        return usize::try_from(symbol.size()).expect("a 64-bit size");
    }
    let section = file
        .section_by_index(symbol.section_index().expect("the symbol is in a section"))
        .expect("the section exists");
    let end = file
        .symbols()
        .filter(|other| {
            other.kind() == SymbolKind::Text && other.section_index() == symbol.section_index()
        })
        .map(|other| other.address())
        .filter(|&address| address > symbol.address())
        .min()
        .unwrap_or(section.address() + section.size());
    usize::try_from(end - symbol.address()).expect("a 64-bit size")
}
