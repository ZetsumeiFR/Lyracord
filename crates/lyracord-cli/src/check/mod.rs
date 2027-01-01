//! `lyracord check`: which sites a build of the client still has, and what sites share of it.
//!
//! What is shared is shown for the one who reads it and decides nothing: a site that needs it says so itself.
//!
//! It always searches anew, because an answer kept from an earlier start would prove nothing.

use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use lyracord_api::SiteId;
use lyracord_image::{Architecture, Image};
use lyracord_locate::{Locator, Resolution, SHARED, Search, SharedId, Site, Subject, resolve};
use serde::Serialize;
use thiserror::Error;

/// The form of the output of `--json`. Fields may be added within one version.
const SCHEMA_VERSION: u32 = 1;

/// Several times the size of a client. An image is read into memory as a whole.
const LARGEST_FILE: u64 = 2 << 30;

#[derive(clap::Args)]
pub struct Arguments {
    /// The client's program: an ELF file for x86_64 or a Mach-O file for arm64
    binary: PathBuf,
    /// Fail only when one of these sites is not ready, such as `typing,ui`. What is listed under `shared` is
    /// no site: it cannot be named here and never makes the check fail
    #[arg(long, value_name = "SITES", value_delimiter = ',')]
    require: Vec<SiteId>,
    /// Print one JSON object instead of lines
    #[arg(long)]
    json: bool,
}

/// Why there is no answer, which is something else than a site that is not ready.
#[derive(Debug, Error)]
enum Failure {
    #[error("cannot check the file")]
    Read(#[from] lyracord_image::Error),
    #[error("cannot check the file: it is larger than 2 GiB")]
    TooLarge,
    #[error("cannot print the result")]
    Print(#[from] io::Error),
}

/// Prints the result. The exit code is 0 when every required site is ready, 1 when one is not, and
/// 3 when there is no answer; clap uses 2 for wrong arguments.
pub fn execute(arguments: &Arguments, locators: &[Locator]) -> ExitCode {
    match run(arguments, locators, &SHARED, &mut io::stdout().lock()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(failure) => {
            let mut text = failure.to_string();
            let mut source = std::error::Error::source(&failure);
            while let Some(cause) = source {
                text = format!("{text}: {cause}");
                source = cause.source();
            }
            eprintln!("error: {text}");
            ExitCode::from(3)
        }
    }
}

/// Whether every required site is ready.
fn run(
    arguments: &Arguments,
    locators: &[Locator],
    shared: &[Locator<SharedId>],
    output: &mut impl Write,
) -> Result<bool, Failure> {
    // Whatever has no size here is refused by the reader, with its reason.
    if fs::metadata(&arguments.binary).is_ok_and(|file| file.len() > LARGEST_FILE) {
        return Err(Failure::TooLarge);
    }
    let image = Image::open(&arguments.binary)?;
    let search = Search::new(&image);
    let sites = resolve(&search, locators, None).sites;
    let shared = resolve(&search, shared, None).sites;
    if arguments.json {
        serde_json::to_writer(&mut *output, &Answer::new(&image, &sites, &shared))
            .map_err(io::Error::from)?;
        writeln!(output)?;
    } else {
        for site in &sites {
            writeln!(output, "{:<12}  {site}", site.id().as_str())?;
        }
        writeln!(output, "shared")?;
        for one in &shared {
            writeln!(output, "  {:<16}  {one}", one.id().name())?;
        }
    }
    output.flush()?;
    let is_required =
        |site: &&Site| arguments.require.is_empty() || arguments.require.contains(&site.id());
    Ok(sites
        .iter()
        .filter(is_required)
        .all(|site| *site.resolution() == Resolution::Ready))
}

#[derive(Serialize)]
struct Answer<'a> {
    schema_version: u32,
    architecture: &'static str,
    /// In hexadecimal digits, or null when the file has none.
    build_id: Option<String>,
    sites: Vec<SiteLine<'a>>,
    shared: Vec<SharedLine<'a>>,
}

#[derive(Serialize)]
struct SiteLine<'a> {
    site: &'static str,
    #[serde(flatten)]
    answer: Line<'a>,
}

#[derive(Serialize)]
struct SharedLine<'a> {
    name: &'static str,
    #[serde(flatten)]
    answer: Line<'a>,
}

#[derive(Serialize)]
struct Line<'a> {
    /// `ready`, `missing`, `ambiguous` or `incompatible`.
    state: &'static str,
    /// The anchor that is missing or ambiguous.
    #[serde(skip_serializing_if = "Option::is_none")]
    anchor: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'a str>,
}

impl<'a> Answer<'a> {
    fn new(image: &Image, sites: &'a [Site], shared: &'a [Site<SharedId>]) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            architecture: match image.architecture() {
                Architecture::X86_64 => "x86_64",
                Architecture::Arm64 => "arm64",
            },
            build_id: image
                .build_id()
                .map(|id| id.iter().map(|byte| format!("{byte:02x}")).collect()),
            sites: sites
                .iter()
                .map(|site| SiteLine {
                    site: site.id().as_str(),
                    answer: Line::new(site),
                })
                .collect(),
            shared: shared
                .iter()
                .map(|one| SharedLine {
                    name: one.id().name(),
                    answer: Line::new(one),
                })
                .collect(),
        }
    }
}

impl<'a> Line<'a> {
    fn new<I: Subject>(site: &'a Site<I>) -> Self {
        let (state, count, reason) = match site.resolution() {
            Resolution::Ready => ("ready", None, None),
            Resolution::Missing { .. } => ("missing", None, None),
            Resolution::Ambiguous { count } => ("ambiguous", Some(*count), None),
            Resolution::Incompatible { reason } => ("incompatible", None, Some(reason.as_str())),
        };
        Self {
            state,
            anchor: site.failed_anchor(),
            count,
            reason,
        }
    }
}

#[cfg(test)]
mod tests;
