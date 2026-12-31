//! Compiles the fixture for one format and reads its symbol table with `object`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use lyracord_image::{Address, Image};
use object::{Object, ObjectSymbol};

/// What the linker was asked for: each one stores its pointers in another way.
#[derive(Clone, Copy, Debug)]
pub enum Variant {
    ElfRela,
    ElfRelr,
    MachoChained,
    MachoRebase,
}

pub struct Fixture {
    pub bytes: Vec<u8>,
    /// The build id or UUID, as `object` reads it.
    pub build_id: Option<Vec<u8>>,
    symbols: BTreeMap<String, u64>,
    sizes: BTreeMap<String, u64>,
}

impl Fixture {
    pub fn address(&self, symbol: &str) -> Address {
        Address(
            *self
                .symbols
                .get(symbol)
                .unwrap_or_else(|| panic!("no symbol {symbol}")),
        )
    }

    /// The size the symbol table gives; Mach-O symbols have none.
    pub fn size(&self, symbol: &str) -> Option<u64> {
        self.sizes.get(symbol).copied().filter(|size| *size > 0)
    }

    pub fn image(&self) -> Image {
        Image::from_bytes(self.bytes.clone()).expect("the fixture is a valid image")
    }

    /// The function symbol that holds the address, from the symbol table alone.
    pub fn owner(&self, address: Address) -> &str {
        self.symbols
            .iter()
            .filter(|(_, start)| **start <= address.0)
            .max_by_key(|(_, start)| **start)
            .map(|(name, _)| name.as_str())
            .expect("a symbol before the address")
    }
}

const SOURCE_FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/files/program");

/// Every fixture this machine can build. The format of this machine always has to build; the
/// other one needs a Rust target that may not be installed, which is printed as SKIPPED.
pub fn fixtures() -> &'static [(Variant, Fixture)] {
    static FIXTURES: OnceLock<Vec<(Variant, Fixture)>> = OnceLock::new();
    FIXTURES.get_or_init(|| {
        [
            Variant::ElfRela,
            Variant::ElfRelr,
            Variant::MachoChained,
            Variant::MachoRebase,
        ]
        .into_iter()
        .filter_map(|variant| build(variant).map(|fixture| (variant, fixture)))
        .collect()
    })
}

fn sysroot() -> PathBuf {
    let output = Command::new(rustc())
        .args(["--print", "sysroot"])
        .output()
        .expect("rustc runs");
    PathBuf::from(String::from_utf8(output.stdout).expect("a path").trim())
}

fn rustc() -> String {
    std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into())
}

fn build(variant: Variant) -> Option<Fixture> {
    let (target, native) = match variant {
        Variant::ElfRela | Variant::ElfRelr => (
            "x86_64-unknown-linux-gnu",
            cfg!(all(target_os = "linux", target_arch = "x86_64")),
        ),
        Variant::MachoChained | Variant::MachoRebase => {
            ("aarch64-apple-darwin", cfg!(target_os = "macos"))
        }
    };
    let libraries = sysroot().join("lib/rustlib").join(target).join("lib");
    if !native && !(libraries.is_dir() && cfg!(target_os = "linux")) {
        println!("SKIPPED {variant:?}: this machine cannot build for {target}");
        return None;
    }
    let folder = tempfile::tempdir().expect("a temporary folder");
    let output = folder.path().join("fixture");
    let mut command = Command::new(rustc());
    command
        .current_dir(SOURCE_FOLDER)
        .args([
            "--edition",
            "2024",
            "-O",
            "-Cpanic=abort",
            "--target",
            target,
            "program.rs",
            "-o",
        ])
        .arg(&output);
    match variant {
        Variant::ElfRela => {
            command.args([
                "-Clink-arg=-lc",
                "-Clink-arg=-Wl,--no-relax,--build-id=sha1",
            ]);
        }
        Variant::ElfRelr => {
            command.args([
                "-Clink-arg=-lc",
                "-Clink-arg=-Wl,-z,pack-relative-relocs,--no-relax,--build-id=none",
            ]);
        }
        Variant::MachoChained => {
            command.arg("-Clink-arg=-Wl,-fixup_chains");
        }
        Variant::MachoRebase => {
            command.arg("-Clink-arg=-Wl,-no_fixup_chains,-no_uuid");
        }
    }
    if matches!(variant, Variant::MachoChained) {
        // From macOS 12 on, Apple's linker counts chained targets from the start of the image.
        command.env("MACOSX_DEPLOYMENT_TARGET", "13.0");
    }
    if native && cfg!(target_os = "macos") {
        command.arg("-Clink-arg=-lSystem");
    } else if !native {
        link_for_macos(&mut command, variant);
    }
    let result = command.output().expect("rustc runs");
    assert!(
        result.status.success(),
        "{variant:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    Some(read(&output))
}

/// Links without a macOS SDK: the linker that comes with Rust, and names left to the loader.
fn link_for_macos(command: &mut Command, variant: Variant) {
    let linker = sysroot().join("lib/rustlib/x86_64-unknown-linux-gnu/bin/rust-lld");
    let args: Vec<_> = command
        .get_args()
        .filter(|arg| !arg.to_string_lossy().starts_with("-Clink-arg=-Wl"))
        .map(ToOwned::to_owned)
        .collect();
    *command = Command::new(rustc());
    command.current_dir(SOURCE_FOLDER).args(args);
    command.arg(format!("-Clinker={}", linker.display())).args([
        "-Clinker-flavor=ld64.lld",
        "-Clink-arg=-undefined",
        "-Clink-arg=dynamic_lookup",
    ]);
    match variant {
        Variant::MachoRebase => {
            command.args(["-Clink-arg=-no_fixup_chains", "-Clink-arg=-no_uuid"]);
        }
        _ => {
            command.arg("-Clink-arg=-fixup_chains");
        }
    }
}

fn read(path: &Path) -> Fixture {
    let bytes = std::fs::read(path).expect("the fixture was linked");
    let file = object::File::parse(&*bytes).expect("object reads the fixture");
    let build_id = file.build_id().unwrap().map(<[u8]>::to_vec);
    let build_id = build_id.or(file.mach_uuid().unwrap().map(|uuid| uuid.to_vec()));
    let macho = matches!(file, object::File::MachO64(_));
    let (mut symbols, mut sizes) = (BTreeMap::new(), BTreeMap::new());
    for symbol in file.symbols().filter(|symbol| symbol.is_definition()) {
        let name = symbol.name().expect("a name in UTF-8");
        let name = if macho {
            name.strip_prefix('_')
        } else {
            Some(name)
        };
        if let Some(name) = name {
            symbols.insert(name.to_owned(), symbol.address());
            sizes.insert(name.to_owned(), symbol.size());
        }
    }
    Fixture {
        build_id,
        bytes,
        symbols,
        sizes,
    }
}
