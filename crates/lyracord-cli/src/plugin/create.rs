//! `lyracord plugin new`: a copy of `templates/plugin` under another name.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};
use lyracord_api::PluginId;

/// The template is itself a working project, named `example`.
const FILES: [(&str, &str); 4] = [
    (
        "Cargo.toml",
        include_str!("../../../../templates/plugin/Cargo.toml"),
    ),
    (
        "plugin.toml",
        include_str!("../../../../templates/plugin/plugin.toml"),
    ),
    (
        "src/lib.rs",
        include_str!("../../../../templates/plugin/src/lib.rs"),
    ),
    (
        ".gitignore",
        include_str!("../../../../templates/plugin/.gitignore"),
    ),
];
const TEMPLATE_SDK: &str = r#"{ path = "../../crates/lyracord-sdk" }"#;

/// `owner/name` on GitHub, set for a release build.
const RELEASE_REPOSITORY: Option<&str> = option_env!("LYRACORD_RELEASE_REPO");
const _: () = assert!(
    match RELEASE_REPOSITORY {
        Some(name) => !name.is_empty(),
        None => true,
    },
    "LYRACORD_RELEASE_REPO is empty: set it to owner/name, or unset it"
);

/// Where a new project gets the SDK. A release build names its repository, and its projects use
/// the tag of the same version there. Any other build uses the checkout it was built from.
fn sdk() -> String {
    match RELEASE_REPOSITORY {
        Some(repository) => format!(
            r#"{{ git = "https://github.com/{repository}", tag = "v{}" }}"#,
            env!("CARGO_PKG_VERSION")
        ),
        None => {
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../lyracord-sdk");
            let path = fs::canonicalize(path)
                .ok()
                .and_then(|path| path.into_os_string().into_string().ok())
                .unwrap_or_else(|| path.to_owned());
            format!("{{ path = {} }}", toml::Value::String(path))
        }
    }
}

pub fn run(id: &str) -> Result<()> {
    let id: PluginId = id.parse()?;
    super::require_free_id(&id)?;
    let folder = Path::new(id.as_str());
    match fs::create_dir(folder) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            bail!("{id} already exists here. Nothing was changed; choose another id or folder.")
        }
        Err(error) => return Err(error).context(format!("cannot create the folder {id}")),
    }
    fs::create_dir(folder.join("src")).context("cannot create the folder src")?;
    for (name, content) in FILES {
        fs::File::create_new(folder.join(name))
            .and_then(|mut file| file.write_all(fill(name, content, &id).as_bytes()))
            .with_context(|| format!("cannot write {id}/{name}"))?;
    }
    println!(
        "Created {id}. Next:\n  cd {id}\n  lyracord plugin build\n  lyracord plugin check\n\
         The plugin is in src/lib.rs, its name and permissions are in plugin.toml."
    );
    Ok(())
}

fn fill(name: &str, content: &str, id: &PluginId) -> String {
    match name {
        "Cargo.toml" => content
            .replace("example-plugin", &format!("{id}-plugin"))
            .replace(TEMPLATE_SDK, &sdk()),
        "plugin.toml" => content
            .replace(r#"id = "example""#, &format!("id = \"{id}\""))
            .replace(r#"name = "Example""#, &format!("name = \"{}\"", title(id))),
        _ => content.to_owned(),
    }
}

/// `quiet-hours` becomes `Quiet hours`.
fn title(id: &PluginId) -> String {
    let words = id.as_str().replace('-', " ");
    let (first, rest) = words.split_at(1);
    first.to_uppercase() + rest
}
