//! Between the contract in `wit/lyracord-plugin.wit` and the trait [`Plugin`].

use std::cell::RefCell;
use std::panic;
use std::thread::LocalKey;

use lyracord_api::{ChannelId, MessageKind, MessageSend, Typing, UploadName, Verdict};

use crate::{Plugin, log};

// The calls across the sandbox's border, written by wit-bindgen.
#[allow(unsafe_code)]
pub mod bindings {
    wit_bindgen::generate!({
        path: "../../wit",
        world: "plugin",
        runtime_path: "::lyracord_sdk::__private::bindings::rt",
        export_macro_name: "export_component",
        pub_export_macro: true,
    });
    pub use wit_bindgen::rt;
}
pub use bindings::export_component;

/// The longest text the sandbox takes. A longer one would stop the plugin.
const TEXT_LIMIT: usize = 64 * 1024;

pub type State<P> = LocalKey<RefCell<Option<P>>>;

/// What `#[export]` says about a plugin.
pub trait Component {
    type Plugin: Plugin;
    const MANIFEST: &'static str;
    /// Empty before `enable` and after `disable`.
    fn state() -> &'static State<Self::Plugin>;
}

fn call<C: Component, T>(work: impl FnOnce(&mut C::Plugin) -> T) -> Option<T> {
    C::state().with_borrow_mut(|plugin| plugin.as_mut().map(work))
}

fn answer(verdict: Option<Verdict<String>>) -> Result<Option<String>, ()> {
    match verdict {
        None | Some(Verdict::Pass) => Ok(None),
        Some(Verdict::Replace(text)) if text.len() > TEXT_LIMIT => {
            log("a replacement over 64 KiB was left out");
            Ok(None)
        }
        Some(Verdict::Replace(text)) => Ok(Some(text)),
        Some(Verdict::Block) => Err(()),
    }
}

impl<C: Component> bindings::Guest for C {
    fn manifest() -> String {
        C::MANIFEST.to_owned()
    }

    fn enable() {
        panic::set_hook(Box::new(|info| log(&info.to_string())));
        let mut plugin = C::Plugin::default();
        plugin.enable();
        C::state().set(Some(plugin));
    }

    fn disable() {
        if let Some(mut plugin) = C::state().take() {
            plugin.disable();
        }
    }

    fn settings_changed() {
        call::<C, _>(Plugin::settings_changed);
    }

    fn message_send(channel: u64, edit: bool, text: String) -> Result<Option<String>, ()> {
        let message = MessageSend {
            channel: ChannelId(channel),
            kind: if edit {
                MessageKind::Edit
            } else {
                MessageKind::New
            },
            text,
        };
        answer(call::<C, _>(|plugin| plugin.message_send(&message)))
    }

    fn upload_name(name: String) -> Result<Option<String>, ()> {
        let upload = UploadName { name };
        answer(call::<C, _>(|plugin| plugin.upload_name(&upload)))
    }

    fn typing(channel: u64) -> bool {
        let typing = Typing {
            channel: ChannelId(channel),
        };
        call::<C, _>(|plugin| plugin.typing(&typing)) == Some(Verdict::Block)
    }
}
