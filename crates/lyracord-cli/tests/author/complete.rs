//! A plugin that uses all of the SDK and tells the log what it got.
use lyracord_sdk::{
    MessageKind, MessageSend, Plugin, Typing, UploadName, Verdict, export, log, settings, storage,
};
use std::convert::Infallible;

#[derive(Default)]
struct Complete {
    active: bool,
}

impl Complete {
    fn read(&mut self) -> String {
        self.active = settings::get("active").unwrap();
        let count: i64 = settings::get("count").unwrap();
        let style: String = settings::get("style").unwrap();
        format!("{} {count} {style}", self.active)
    }
}

#[export]
impl Plugin for Complete {
    fn enable(&mut self) {
        let read = self.read();
        let unknown = settings::get::<bool>("nothing");
        let wrong = settings::get::<i64>("active");
        log(&format!("enabled: {read}; unknown {unknown:?}; wrong type {wrong:?}"));

        let before = storage::get("key").unwrap();
        storage::set("key", &[1, 2, 3]).unwrap();
        let kept = storage::get("key").unwrap();
        storage::remove("key").unwrap();
        let after = storage::get("key").unwrap();
        let refused = storage::set("key", &[0; 65 * 1024]).is_err();
        log(&format!(
            "storage: {before:?}, then {kept:?}, then {after:?}; too much refused: {refused}"
        ));
        let starts = storage::get("starts").unwrap().map_or(0, |v| v[0]) + 1;
        storage::set("starts", &[starts]).unwrap();
    }

    fn disable(&mut self) {
        let starts = storage::get("starts").unwrap().unwrap()[0];
        log(&format!("disabled after {starts} starts"));
    }

    fn settings_changed(&mut self) {
        log(&format!("settings: {}", self.read()));
    }

    fn message_send(&mut self, message: &MessageSend) -> Verdict<String> {
        if message.text.is_empty() {
            return Verdict::Block;
        }
        if !self.active && message.kind == MessageKind::Edit {
            return Verdict::Replace("x".repeat(65 * 1024));
        }
        let kind = match message.kind {
            MessageKind::New => "new",
            MessageKind::Edit => "edit",
        };
        Verdict::Replace(format!("{kind} in {}: {}", message.channel.0, message.text))
    }

    fn upload_name(&mut self, upload: &UploadName) -> Verdict<String> {
        Verdict::Replace(format!("{}.txt", upload.name))
    }

    fn typing(&mut self, _: &Typing) -> Verdict<Infallible> {
        if self.active {
            Verdict::Block
        } else {
            Verdict::Pass
        }
    }
}
