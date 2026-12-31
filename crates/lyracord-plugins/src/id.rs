//! The names of all built-in plugins, in one place.

use lyracord_api::PluginId;

macro_rules! built_in {
    ($($name:ident = $id:literal,)*) => {
        /// A built-in plugin's manifest takes its id from here, so none can be missing.
        #[derive(Clone, Copy)]
        pub(crate) enum BuiltIn {
            $($name,)*
        }

        impl BuiltIn {
            const ALL: &[Self] = &[$(Self::$name,)*];

            pub(crate) const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$name => $id,)*
                }
            }
        }
    };
}

built_in! {
    AnonymiseFileNames = "anonymise-file-names",
    ClearUrls = "clear-urls",
    // Reserved until the plugin exists.
    ImageZoom = "image-zoom",
    NoTrack = "no-track",
    SendTimestamps = "send-timestamps",
    // Reserved until the plugin exists.
    ShikiCodeblocks = "shiki-codeblocks",
    SilentTyping = "silent-typing",
}

/// Whether the id belongs to a built-in plugin, also one that is still to come. Built-in plugins
/// are registered first, so another plugin with such an id could never run.
pub fn is_built_in(id: &PluginId) -> bool {
    BuiltIn::ALL.iter().any(|one| one.as_str() == id.as_str())
}
