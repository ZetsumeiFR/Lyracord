use lyracord_sdk::{MessageSend, Plugin, Verdict, export, settings};

#[derive(Default)]
struct MyPlugin {
    wave: String,
}

#[export]
impl Plugin for MyPlugin {
    fn enable(&mut self) {
        self.settings_changed();
    }

    fn settings_changed(&mut self) {
        self.wave = settings::get("wave").unwrap_or_default();
    }

    fn message_send(&mut self, message: &MessageSend) -> Verdict<String> {
        Verdict::Replace(format!("{} {}", message.text, self.wave))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lyracord_sdk::{ChannelId, MessageKind};

    #[test]
    fn a_message_ends_with_the_wave() {
        let mut plugin = MyPlugin { wave: "o/".into() };
        let message = MessageSend {
            channel: ChannelId(1),
            kind: MessageKind::New,
            text: "Hello".into(),
        };
        let expected = Verdict::Replace("Hello o/".to_owned());
        assert_eq!(plugin.message_send(&message), expected);
    }
}
