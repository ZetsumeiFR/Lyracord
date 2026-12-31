wit_bindgen::generate!({path:"../../../../wit",world:"plugin"});

struct Fixture;
#[cfg(feature = "unicode")]
type Matcher = regex::Regex;
#[cfg(feature = "lite")]
type Matcher = regex_lite::Regex;
#[cfg(any(feature = "unicode", feature = "lite"))]
static MATCHER: std::sync::OnceLock<Matcher> = std::sync::OnceLock::new();

#[cfg(feature = "table")]
static TABLE: [u32; 3000] = {
    let mut t = [0; 3000];
    let mut n = 1u32;
    let mut i = 0;
    while i < 3000 {
        n = n.wrapping_mul(1664525).wrapping_add(1013904223);
        t[i] = n;
        i += 1;
    }
    t
};
impl Guest for Fixture {
    fn manifest() -> String {
        include_str!("../plugin.toml").into()
    }
    fn enable() {
        #[cfg(feature = "unicode")]
        MATCHER.get_or_init(|| Matcher::new(r"(?i)\p{Greek}+").unwrap());
        #[cfg(feature = "lite")]
        MATCHER.get_or_init(|| Matcher::new(r"(?i)[a-z]+://[^ ]+").unwrap());
    }
    fn disable() {}
    fn settings_changed() {}
    fn message_send(_: u64, _: bool, text: String) -> Result<Option<String>, ()> {
        #[cfg(feature = "json")]
        {
            let value: serde_json::Value = serde_json::from_str(&text).map_err(|_| ())?;
            if value.as_str().is_none() {
                return Err(());
            }
        }
        #[cfg(any(feature = "unicode", feature = "lite"))]
        if !MATCHER.get().unwrap().is_match(&text) {
            return Err(());
        }
        #[cfg(feature = "table")]
        if TABLE[text.len() % TABLE.len()] == 0 {
            return Err(());
        }
        drop(text);
        Ok(Some("edited".into()))
    }
    fn upload_name(_: String) -> Result<Option<String>, ()> {
        Ok(None)
    }
    fn typing(_: u64) -> bool {
        false
    }
}
export!(Fixture);
