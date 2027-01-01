//! Makes or checks the copy of a stored build on a Mac. It never starts the client's program, so it does not try the copy
//! out as `lyracord launch` does, and no sign-in goes over from an older copy:
//! `make-copy <Lyracord's data folder> <the build's Discord.app> <version> <package hash> <guard library>`

#[cfg(target_os = "macos")]
use std::{path::Path, time::Instant};

#[cfg(target_os = "macos")]
use lyracord_core::{copy::CopyRecord, paths::Paths};
#[cfg(target_os = "macos")]
use lyracord_macos::{Apple, Copies, DISCORD, Source, ToolError, Tools};
#[cfg(target_os = "macos")]
use plist::Dictionary;

/// Apple's tools without those that start the program of a copy.
#[cfg(target_os = "macos")]
struct Still;

#[cfg(target_os = "macos")]
impl Tools for Still {
    fn verify(&self, app: &Path, signer: Option<&str>) -> Result<(), ToolError> {
        Apple.verify(app, signer)
    }

    fn entitlements(&self, program: &Path) -> Result<Dictionary, ToolError> {
        Apple.entitlements(program)
    }

    fn sign(&self, code: &Path, entitlements: Option<&Path>) -> Result<(), ToolError> {
        Apple.sign(code, entitlements)
    }

    fn code(&self, program: &Path) -> Result<String, ToolError> {
        Apple.code(program)
    }

    fn is_running(&self, program: &Path) -> bool {
        Apple.is_running(program)
    }

    fn try_out(&self, _: &Path) -> Result<(), ToolError> {
        Ok(())
    }

    fn hand_over(&self, old: &Path, _: &Path) -> Result<(), ToolError> {
        Err(not_started(old))
    }

    fn forget(&self, program: &Path) -> Result<(), ToolError> {
        Err(not_started(program))
    }
}

#[cfg(target_os = "macos")]
fn not_started(program: &Path) -> ToolError {
    ToolError::Failed {
        tool: program.to_owned(),
        message: "make-copy starts nothing".to_owned(),
    }
}

#[cfg(target_os = "macos")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [data, app, version, package, guard] = arguments.as_slice() else {
        return Err("five arguments are needed, see the first lines of this file".into());
    };
    let paths = Paths {
        config: data.into(),
        data: data.into(),
    };
    let copies = Copies {
        paths: &paths,
        guard: Path::new(guard),
        tools: Still,
    };
    let source = Source {
        app: Path::new(app),
        version: version.clone(),
        package: package.clone(),
        original: DISCORD,
    };
    let started = Instant::now();
    let copy = copies.ready(&source)?;
    println!("ready after {} ms", started.elapsed().as_millis());
    println!("program={}", copy.program.display());
    println!("record={:?}", CopyRecord::read(&paths.copy()));
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn main() {}
