//! The `#[export]` attribute of `lyracord-sdk`, which documents it.

use std::path::Path;

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote};
use syn::{Error, ImplItem, ItemImpl, Result};

/// Each event method and the permissions of which it needs at least one.
const EVENTS: [(&str, &[&str]); 3] = [
    ("message_send", &["message-send", "message-edit"]),
    ("upload_name", &["upload-name"]),
    ("typing", &["typing"]),
];

#[proc_macro_attribute]
pub fn export(
    arguments: proc_macro::TokenStream,
    item: proc_macro::TokenStream,
) -> proc_macro::TokenStream {
    let folder = std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default();
    let manifest = std::fs::read_to_string(Path::new(&folder).join("plugin.toml"))
        .map_err(|error| format!("cannot read plugin.toml next to Cargo.toml: {error}"));
    let item = TokenStream::from(item);
    let exported = expand(arguments.into(), item.clone(), manifest)
        .unwrap_or_else(|error| error.into_compile_error());
    // The author's own code stays in place, so its own errors are shown too.
    quote!(#item #exported).into()
}

fn expand(
    arguments: TokenStream,
    item: TokenStream,
    manifest: std::result::Result<String, String>,
) -> Result<TokenStream> {
    if !arguments.is_empty() {
        return Err(Error::new_spanned(
            arguments,
            "`#[export]` takes no arguments",
        ));
    }
    let item: ItemImpl = syn::parse2(item).map_err(|_| misplaced(Span::call_site()))?;
    let is_plugin = item.trait_.as_ref().is_some_and(|(path, _)| {
        path.segments
            .last()
            .is_some_and(|last| last.ident == "Plugin")
    });
    if !is_plugin {
        return Err(misplaced(Span::call_site()));
    }
    if !item.generics.params.is_empty() {
        return Err(Error::new_spanned(
            &item.generics,
            "a plugin cannot be generic: export one concrete type",
        ));
    }
    let manifest = manifest.map_err(|text| Error::new(Span::call_site(), text))?;
    check_permissions(&item, &declared(&manifest)?)?;

    let plugin = &item.self_ty;
    Ok(quote! {
        // Outside WebAssembly nothing else uses the plugin, and the compiler would call it unused.
        const _: fn() -> #plugin = <#plugin as ::std::default::Default>::default;
        // Lands at the root of the crate wherever the plugin is, so a second one is an error
        // that names the mistake.
        #[cfg(target_arch = "wasm32")]
        #[doc(hidden)]
        #[macro_export]
        macro_rules! only_one_export_in_a_plugin_crate { () => {}; }
        #[cfg(target_arch = "wasm32")]
        const _: () = {
            struct Exported;
            ::std::thread_local! {
                static PLUGIN: ::std::cell::RefCell<::std::option::Option<#plugin>> =
                    const { ::std::cell::RefCell::new(::std::option::Option::None) };
            }
            impl ::lyracord_sdk::__private::Component for Exported {
                type Plugin = #plugin;
                const MANIFEST: &'static str =
                    ::std::include_str!(::std::concat!(::std::env!("CARGO_MANIFEST_DIR"), "/plugin.toml"));
                fn state() -> &'static ::lyracord_sdk::__private::State<#plugin> {
                    &PLUGIN
                }
            }
            ::lyracord_sdk::__private::export_component!(
                Exported with_types_in ::lyracord_sdk::__private::bindings
            );
        };
    })
}

fn misplaced(span: Span) -> Error {
    Error::new(
        span,
        "`#[export]` belongs above `impl Plugin for YourPlugin { ... }`",
    )
}

/// The permissions in `plugin.toml`. Whether they exist, and the rest of the file, is up to
/// `lyracord plugin check`.
fn declared(manifest: &str) -> Result<Vec<String>> {
    let table: toml::Table = manifest
        .parse()
        .map_err(|error| Error::new(Span::call_site(), format!("plugin.toml: {error}")))?;
    let permissions = table.get("permissions").and_then(toml::Value::as_array);
    Ok(permissions
        .into_iter()
        .flatten()
        .filter_map(|one| one.as_str().map(str::to_owned))
        .collect())
}

fn check_permissions(item: &ItemImpl, declared: &[String]) -> Result<()> {
    let mut errors: Option<Error> = None;
    for one in &item.items {
        let ImplItem::Fn(method) = one else { continue };
        let name = &method.sig.ident;
        let Some((_, needed)) = EVENTS.iter().find(|(event, _)| name == event) else {
            continue;
        };
        if declared.iter().any(|own| needed.contains(&own.as_str())) {
            continue;
        }
        let listed = needed
            .iter()
            .map(|one| format!("{one:?}"))
            .collect::<Vec<_>>()
            .join(" or ");
        let error = Error::new_spanned(
            name.to_token_stream(),
            format!(
                "missing permission: `{name}` is never called without {listed} in the \
                 `permissions` of plugin.toml"
            ),
        );
        match &mut errors {
            Some(all) => all.combine(error),
            None => errors = Some(error),
        }
    }
    errors.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: &str = r#"permissions = ["message-edit", "upload-name", "typing"]"#;

    fn refusal(item: TokenStream, manifest: &str) -> String {
        let error = expand(TokenStream::new(), item, Ok(manifest.to_owned())).unwrap_err();
        let texts: Vec<_> = error.into_iter().map(|one| one.to_string()).collect();
        texts.join("\n")
    }

    #[test]
    fn every_method_without_its_permission_is_named() {
        let item = quote! {
            impl lyracord_sdk::Plugin for Mine {
                fn enable(&mut self) {}
                fn message_send(&mut self, _: &MessageSend) -> Verdict<String> { todo!() }
                fn upload_name(&mut self, _: &UploadName) -> Verdict<String> { todo!() }
                fn typing(&mut self, _: &Typing) -> Verdict<Infallible> { todo!() }
            }
        };
        assert!(expand(TokenStream::new(), item.clone(), Ok(ALL.to_owned())).is_ok());
        let told = refusal(item.clone(), "permissions = [\"typing\"]");
        assert!(
            told.contains("\"message-send\" or \"message-edit\""),
            "{told}"
        );
        assert!(told.contains("\"upload-name\""), "{told}");
        assert!(!told.contains("\"typing\""), "{told}");
        assert_eq!(refusal(item, "").lines().count(), 3);
    }

    #[test]
    fn a_misplaced_attribute_and_a_generic_plugin_are_refused() {
        for item in [
            quote!(
                struct Mine;
            ),
            quote!(impl Mine {}),
            quote!(impl Default for Mine {}),
        ] {
            assert!(refusal(item, ALL).contains("impl Plugin for"));
        }
        assert!(
            refusal(
                quote!(
                    impl<T> Plugin for Mine<T> {}
                ),
                ALL
            )
            .contains("generic")
        );
        assert!(
            refusal(quote!(impl Plugin for Mine {}), "permissions = [").contains("plugin.toml")
        );
    }
}
