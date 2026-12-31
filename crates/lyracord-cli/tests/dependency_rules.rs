//! Which workspace crates may depend on which, checked on what cargo itself reports.

use std::collections::{BTreeMap, BTreeSet};

use cargo_metadata::{DependencyKind, MetadataCommand};

/// Each workspace crate and the workspace crates it declares, with the dependency kind.
type Graph = BTreeMap<String, Vec<(String, DependencyKind)>>;

fn workspace_graph() -> Graph {
    let metadata = MetadataCommand::new()
        .manifest_path(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
        .no_deps()
        .exec()
        .expect("cargo metadata runs on this workspace");
    let members: BTreeSet<String> = metadata
        .packages
        .iter()
        .map(|package| package.name.to_string())
        .collect();
    metadata
        .packages
        .into_iter()
        .map(|package| {
            let edges = package
                .dependencies
                .into_iter()
                .filter(|dependency| members.contains(&dependency.name))
                .map(|dependency| (dependency.name, dependency.kind))
                .collect();
            (package.name.to_string(), edges)
        })
        .collect()
}

/// Panics on an unknown name, so that a renamed crate cannot pass a rule by being absent.
fn edges<'graph>(graph: &'graph Graph, name: &str) -> &'graph [(String, DependencyKind)] {
    graph
        .get(name)
        .unwrap_or_else(|| panic!("{name} is not a workspace crate"))
}

#[test]
fn api_depends_on_no_workspace_crate() {
    let graph = workspace_graph();
    let found = edges(&graph, "lyracord-api");
    assert!(found.is_empty(), "lyracord-api depends on {found:?}");
}

#[test]
fn plugins_depend_only_on_api() {
    let graph = workspace_graph();
    edges(&graph, "lyracord-api");
    let found: Vec<_> = edges(&graph, "lyracord-plugins")
        .iter()
        .filter(|(name, _)| name != "lyracord-api")
        .collect();
    assert!(found.is_empty(), "lyracord-plugins depends on {found:?}");
}

#[test]
fn cli_never_reaches_host_or_hook() {
    let graph = workspace_graph();
    let forbidden = ["lyracord-host", "lyracord-hook"];
    for name in forbidden {
        edges(&graph, name);
    }
    // Every direct dependency counts. Further down, a dev-dependency is not linked into the CLI.
    let mut pending: Vec<Vec<&str>> = edges(&graph, "lyracord-cli")
        .iter()
        .map(|(name, _)| vec!["lyracord-cli", name.as_str()])
        .collect();
    let mut seen = BTreeSet::new();
    while let Some(path) = pending.pop() {
        let last = path[path.len() - 1];
        assert!(
            !forbidden.contains(&last),
            "lyracord-cli reaches a forbidden crate: {}",
            path.join(" -> ")
        );
        if !seen.insert(last) {
            continue;
        }
        for (name, kind) in edges(&graph, last) {
            if *kind != DependencyKind::Development {
                let mut next = path.clone();
                next.push(name);
                pending.push(next);
            }
        }
    }
}
