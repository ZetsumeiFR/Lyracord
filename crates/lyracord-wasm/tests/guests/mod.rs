// Not every test file uses every helper.
#![allow(dead_code)]

use lyracord_api::{ChannelId, MessageKind, MessageSend, SiteId};
use lyracord_core::{engine::Engine, settings::SettingsStore};
use lyracord_wasm::{ComponentPlugin, PluginServices, Sandbox};
use std::{fs, path::Path};

pub fn sandbox() -> Sandbox {
    Sandbox::open(Path::new(env!("LYRACORD_BUILT_HELPER"))).unwrap()
}

pub fn write(dir: &Path, id: &str, change: (&str, &str)) {
    write_permissions(dir, id, change, false);
}
pub fn write_permissions(dir: &Path, id: &str, change: (&str, &str), storage: bool) {
    let text = format!(
        "api-version = \"1.0.0\"\nid = \"{id}\"\nversion = \"1.0.0\"\nname = \"Fixture\"\npermissions = [\"message-send\", \"message-edit\", \"typing\", \"upload-name\"]\n"
    );
    let text = if storage {
        text.replace("\"upload-name\"]", "\"upload-name\", \"storage\"]")
    } else {
        text
    };
    let text = text + "[[settings]]\nkey = \"flag\"\nlabel = \"Flag\"\ndefault = false\n";
    let source = include_str!("plugin.wat")
        .replace(
            "@MANIFEST@",
            &text
                .bytes()
                .map(|b| format!("\\{b:02x}"))
                .collect::<String>(),
        )
        .replace("@LENGTH@", &text.len().to_string())
        .replace(change.0, change.1);
    let source = [
        "MANIFEST_BODY",
        "ENABLE",
        "DISABLE",
        "CHANGED",
        "MESSAGE",
        "UPLOAD",
        "TYPING",
    ]
    .into_iter()
    .fold(source, |s, k| s.replace(&format!("@{k}@"), ""));
    let folder = dir.join(id);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("plugin.toml"), text).unwrap();
    fs::write(folder.join("plugin.wasm"), wat::parse_str(source).unwrap()).unwrap();
}

pub fn load(sandbox: &Sandbox, dir: &Path) -> Vec<ComponentPlugin> {
    let mut plugins: Vec<_> = sandbox
        .discover(dir.into())
        .unwrap()
        .into_iter()
        .map(|(_, r)| r.unwrap())
        .collect();
    plugins.sort_by(|a, b| a.manifest().id.cmp(&b.manifest().id));
    plugins
}

pub fn start(dir: &Path, plugins: Vec<ComponentPlugin>) -> (Engine, SettingsStore) {
    let services =
        PluginServices::open(&dir.join("store"), plugins.iter().map(|p| &p.manifest().id)).unwrap();
    start_with_engine(dir, plugins, Engine::new(services))
}

pub fn start_with_engine(
    dir: &Path,
    plugins: Vec<ComponentPlugin>,
    engine: Engine,
) -> (Engine, SettingsStore) {
    engine.set_ready_sites(SiteId::ALL.into());
    let settings = SettingsStore::new(dir.join("settings"));
    let loaded = settings
        .update(|edit| {
            for plugin in &plugins {
                let m = plugin.manifest();
                edit.consent_component(&m.id, plugin.sha256(), &m.permissions);
                edit.set_wanted(&m.id, true);
            }
            Ok(())
        })
        .unwrap();
    engine
        .update_settings(|| Ok::<_, ()>(loaded.settings))
        .unwrap();
    for plugin in plugins {
        plugin.register(&engine).unwrap().join().unwrap().unwrap();
    }
    (engine, settings)
}

pub fn event() -> MessageSend {
    MessageSend {
        channel: ChannelId(1),
        kind: MessageKind::New,
        text: "fixture".into(),
    }
}
