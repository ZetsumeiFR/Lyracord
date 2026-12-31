//! `docs/plugins.md`, followed literally. Its Rust blocks are doc tests of `lyracord-sdk`.

mod author;
use std::fmt::Write;
use std::path::Path;
use std::process::Command;

use author::{Author, run};

const GUIDE: &str = include_str!("../../../docs/plugins.md");

struct Block {
    language: String,
    /// The last line before the block.
    before: String,
    text: String,
}

fn blocks() -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut before = String::new();
    let mut lines = GUIDE.lines();
    while let Some(line) = lines.next() {
        if let Some(language) = line.trim_start().strip_prefix("```") {
            let indent = line.len() - line.trim_start().len();
            let mut text = String::new();
            for line in lines.by_ref().take_while(|line| line.trim_start() != "```") {
                text += line.get(indent..).unwrap_or_default();
                text.push('\n');
            }
            blocks.push(Block {
                language: language.to_owned(),
                before: std::mem::take(&mut before),
                text,
            });
        } else if !line.trim().is_empty() {
            line.clone_into(&mut before);
        }
    }
    blocks
}

/// The file that a block is for: `Put this into \`src/lib.rs\`:`
fn file(block: &Block) -> Option<&str> {
    block
        .before
        .strip_prefix("Put this into `")?
        .strip_suffix("`:")
}

#[test]
fn the_commands_and_files_lead_to_a_passing_check() {
    let mut script = String::from("set -euo pipefail\n");
    for block in blocks() {
        if block.language == "sh" {
            script += &block.text;
        } else if let Some(file) = file(&block) {
            writeln!(
                script,
                "cat > '{file}' <<'END OF FILE'\n{}END OF FILE",
                block.text
            )
            .unwrap();
        }
    }
    for part in [
        "plugin new",
        "plugin.toml",
        "src/lib.rs",
        "plugin build",
        "plugin check",
    ] {
        assert!(script.contains(part), "the guide lost {part}: {script}");
    }

    let author = Author::new();
    let program = Path::new(env!("CARGO_BIN_EXE_lyracord")).parent().unwrap();
    let mut path = vec![program.to_owned()];
    path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    let said = run(Command::new("bash")
        .args(["-c", &script])
        .env("PATH", std::env::join_paths(path).unwrap())
        .current_dir(author.path("")));
    said.accepts(&["became \"HELLO FROM LYRACORD PLUGIN CHECK!\"", "OK"]);
}

#[test]
fn the_examples_of_plugin_toml_are_valid() {
    let mut examples = 0;
    for block in blocks().iter().filter(|one| one.language == "toml") {
        let text = if file(block).is_some() {
            block.text.clone()
        } else {
            let head = "api-version = \"1.0.0\"\nid = \"a\"\nname = \"A\"\nversion = \"1.0.0\"\n";
            format!("{head}permissions = [\"message-send\"]\n{}", block.text)
        };
        let result = lyracord_wasm::parse_manifest(&text);
        assert!(result.is_ok(), "{result:?}: {text}");
        examples += 1;
    }
    assert_eq!(examples, 3);
}
