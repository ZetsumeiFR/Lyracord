use std::net::{Ipv4Addr, Ipv6Addr};
use std::ops::Range;

use icu_properties::props::{
    GeneralCategory, GeneralCategoryGroup, SentenceTerminal, TerminalPunctuation,
};
use icu_properties::{CodePointMapData, CodePointSetData};
use idna::uts46::{AsciiDenyList, DnsLength, Hyphens, Uts46};

use lyracord_api::{Host, Manifest, MessageSend, Permission, Plugin, PluginError, SiteId, Verdict};

use crate::markdown::{self, Edit, Token};

/// One tracking parameter, matched by its exact name.
struct Rule {
    name: &'static str,
    /// The only domain, subdomains included, where the name means tracking. `None`: every site.
    site: Option<&'static str>,
}

const fn everywhere(name: &'static str) -> Rule {
    Rule { name, site: None }
}

const fn on(site: &'static str, name: &'static str) -> Rule {
    Rule {
        name,
        site: Some(site),
    }
}

/// Written from what each vendor says about its own parameter. Where a vendor documents
/// nothing, the source is a public description and says so.
const RULES: &[Rule] = &[
    // Google Analytics campaign tags: https://support.google.com/analytics/answer/10917952
    everywhere("utm_source"),
    everywhere("utm_medium"),
    everywhere("utm_campaign"),
    everywhere("utm_term"),
    everywhere("utm_content"),
    everywhere("utm_id"),
    everywhere("utm_source_platform"),
    everywhere("utm_creative_format"),
    everywhere("utm_marketing_tactic"),
    // Google Ads click id: https://support.google.com/google-ads/answer/3095550
    everywhere("gclid"),
    // Google Ads click ids for iOS: https://support.google.com/google-ads/answer/10417364
    everywhere("gbraid"),
    everywhere("wbraid"),
    // Google Marketing Platform click id: https://en.wikipedia.org/wiki/Click_identifier
    everywhere("dclid"),
    // Meta click id: https://developers.facebook.com/docs/marketing-api/conversions-api/parameters/fbp-and-fbc/
    everywhere("fbclid"),
    // Microsoft Advertising click id: https://help.ads.microsoft.com/apex/index/3/en/60000
    // That page renders by script; the name is also in https://en.wikipedia.org/wiki/Click_identifier
    everywhere("msclkid"),
    // TikTok click id: https://business-api.tiktok.com/portal/docs/send-tiktok-click-id-ttclid/v1.3
    everywhere("ttclid"),
    // X Ads click id: https://docs.x.com/x-ads-api/measurement/web-conversions
    everywhere("twclid"),
    // Yandex click id: https://en.wikipedia.org/wiki/Click_identifier
    everywhere("yclid"),
    // Mailchimp campaign and subscriber ids: https://mailchimp.com/developer/marketing/docs/e-commerce/
    everywhere("mc_cid"),
    everywhere("mc_eid"),
    // HubSpot email link ids: https://maxchadwick.xyz/tracking-query-params-registry/
    everywhere("_hsenc"),
    everywhere("_hsmi"),
    // Share ids, no vendor documentation: https://unsnitch.com/guides/
    on("youtube.com", "si"),
    on("youtu.be", "si"),
    on("open.spotify.com", "si"),
    on("instagram.com", "igsh"),
    // The older name: https://programmercat.com/blog/utm-parameters-fbclid-igshid-explained/
    on("instagram.com", "igshid"),
];

/// Removes tracking parameters from the links of new and edited messages.
pub struct ClearUrls(Manifest);

impl ClearUrls {
    #[must_use]
    pub fn new() -> Self {
        Self(crate::manifest(
            crate::id::BuiltIn::ClearUrls,
            "ClearURLs",
            "Removes tracking parameters from links you send or edit.",
            SiteId::MessageSend,
            &[Permission::MessageSend, Permission::MessageEdit],
            vec![],
        ))
    }
}

impl Default for ClearUrls {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for ClearUrls {
    fn manifest(&self) -> &Manifest {
        &self.0
    }

    fn message_send(
        &mut self,
        _host: &dyn Host,
        event: &MessageSend,
    ) -> Result<Verdict<String>, PluginError> {
        let text = &event.text;
        let edits: Vec<Edit> = markdown::tokens(text)
            .into_iter()
            .filter_map(|token| match token {
                Token::Link { span, certain } => clean_link(text, span, certain),
                Token::Code { .. } => None,
            })
            .collect();
        Ok(markdown::apply(text, &edits).map_or(Verdict::Pass, Verdict::Replace))
    }
}

/// The link's query without its tracking fields, or `None` when it keeps them all.
///
/// Each field between `?`, `&` and `#` is judged once, on the bytes as typed. A field goes
/// only when its name is listed and its value surely ends where the field does. With it goes
/// one `&`, or the `?` when nothing else is left. Every other byte stays.
fn clean_link(text: &str, span: Range<usize>, certain: bool) -> Option<Edit> {
    let link = &text[span.clone()];
    if !escapes_are_valid(link) {
        return None;
    }
    let address = &link[..link.find('#').unwrap_or(link.len())];
    let mark = address.find('?')?;
    let host = host_name(&address[..mark])?;
    let fields: Vec<&str> = address[mark + 1..].split('&').collect();
    if fields
        .iter()
        .any(|field| is_listed(field, &host) && holds_typed_text(field))
    {
        return None;
    }
    let at_end = address.len() == link.len();
    let last = fields.len() - 1;
    let mut gone: Vec<bool> = fields
        .iter()
        .enumerate()
        .map(|(index, field)| is_tracking(field, &host) && (certain || !at_end || index < last))
        .collect();
    let mut query = rebuild(&fields, &gone)?;
    let new_end = query.bytes().last().or(address[..mark].bytes().last());
    if at_end && gone[last] && new_end.is_some_and(markdown::dropped_at_end) {
        // Discord would now end the link before that character.
        gone[last] = false;
        query = rebuild(&fields, &gone)?;
    }
    Some(Edit {
        range: span.start + mark..span.start + address.len(),
        text: query,
    })
}

/// The new `?` and query, or `None` when no field goes.
fn rebuild(fields: &[&str], gone: &[bool]) -> Option<String> {
    if !gone.contains(&true) {
        return None;
    }
    let kept: Vec<&str> = fields
        .iter()
        .zip(gone)
        .filter_map(|(field, gone)| (!gone).then_some(*field))
        .collect();
    Some(if kept.iter().all(|field| field.is_empty()) {
        String::new()
    } else {
        format!("?{}", kept.join("&"))
    })
}

/// The lowercase host of `scheme://user@host:port/path`, or `None` unless it is well formed.
fn host_name(base: &str) -> Option<String> {
    let (_, location) = base.split_once("://")?;
    let authority = &location[..location.find('/').unwrap_or(location.len())];
    let address = match authority.rsplit_once('@') {
        Some((user, address)) => {
            let plain = user
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:%".contains(&byte));
            plain.then_some(address)?
        }
        None => authority,
    };
    let (host, port) = if address.starts_with('[') {
        let close = address.find(']')?;
        let ip: Ipv6Addr = address[1..close].parse().ok()?;
        (ip.to_string(), &address[close + 1..])
    } else {
        let (host, port) = address.split_at(address.find(':').unwrap_or(address.len()));
        (valid_host(host)?, port)
    };
    let port_valid = match port.strip_prefix(':') {
        Some(digits) => {
            digits.bytes().all(|byte| byte.is_ascii_digit()) && digits.parse::<u16>().is_ok()
        }
        None => port.is_empty(),
    };
    port_valid.then(|| host.trim_end_matches('.').to_owned())
}

/// The lowercase ASCII form of a host that is surely a name or an IPv4 address, or `None`.
///
/// A name follows the DNS rules for ASCII labels and the IDNA rules for internationalised ones,
/// both checked by the maintained `idna` crate, which also refuses broken Punycode such as
/// `xn--a` and maps full-width dots and digits as browsers do. A name whose last label then
/// reads as a number, decimal or `0x` hex, must be a dotted IPv4 address.
fn valid_host(host: &str) -> Option<String> {
    let ascii = Uts46::new()
        .to_ascii(
            host.as_bytes(),
            AsciiDenyList::STD3,
            Hyphens::CheckFirstLast,
            DnsLength::VerifyAllowRootDot,
        )
        .ok()?;
    let name = ascii.strip_suffix('.').unwrap_or(&ascii);
    let last = name.rsplit('.').next().unwrap_or(name);
    let hex = last
        .strip_prefix("0x")
        .is_some_and(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()));
    if hex || (!last.is_empty() && last.bytes().all(|byte| byte.is_ascii_digit())) {
        return name.parse::<Ipv4Addr>().ok().map(|ip| ip.to_string());
    }
    Some(ascii.into_owned())
}

/// Every `%` starts an escape of two hexadecimal digits.
fn escapes_are_valid(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.iter().enumerate().all(|(at, byte)| {
        *byte != b'%'
            || bytes
                .get(at + 1..at + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
    })
}

/// ASCII letters, digits, `-._+` and escapes, which [`clean_link`] checked, without `..`.
/// Anything else may be text after the link, or a field that Discord or the site splits
/// differently.
fn is_plain_value(value: &str) -> bool {
    !value.contains("..")
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-._+%".contains(&byte))
}

/// Whether the field's name is a tracking parameter on this host.
fn is_listed(field: &str, host: &str) -> bool {
    let name = field.split_once('=').map_or(field, |(name, _)| name);
    RULES.iter().any(|rule| {
        rule.name == name
            && rule.site.is_none_or(|site| {
                host.strip_suffix(site)
                    .is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
            })
    })
}

fn is_tracking(field: &str, host: &str) -> bool {
    let value = field.split_once('=').map_or("", |(_, value)| value);
    is_listed(field, host) && is_plain_value(value)
}

/// Whether the value may hold words the user typed against the link: a letter right after a
/// mark that ends a sentence, a clause, a bracket or a quote, as in `si=Z.Thanks`, `si=Z）Thanks`
/// or `si=Z؟Thanks`, or a letter of a script other than Latin. Then nothing of the link is removed,
/// also when the value is a real one such as `utm_source=example.com`: that loss is accepted.
fn holds_typed_text(field: &str) -> bool {
    let value = field.split_once('=').map_or("", |(_, value)| value);
    let mut after_mark = false;
    value.chars().any(|c| {
        let typed = c.is_alphabetic() && (after_mark || !is_latin(c));
        after_mark = is_mark_before_text(c) || (after_mark && !c.is_alphanumeric());
        typed
    })
}

/// A mark that may end the user's sentence or quotation: Unicode's Terminal_Punctuation and
/// Sentence_Terminal (`. , : ; ! ?` in every script, such as `。，؟`), the general categories Pe,
/// Pi and Pf (closing brackets, and quotes, which close in some languages and open in others),
/// and the ASCII quotes. The tables are the Unicode data compiled into `icu_properties`.
fn is_mark_before_text(c: char) -> bool {
    let closing = GeneralCategoryGroup::ClosePunctuation
        .union(GeneralCategoryGroup::InitialPunctuation)
        .union(GeneralCategoryGroup::FinalPunctuation);
    c == '"'
        || c == '\''
        || closing.contains(CodePointMapData::<GeneralCategory>::new().get(c))
        || CodePointSetData::new::<TerminalPunctuation>().contains(c)
        || CodePointSetData::new::<SentenceTerminal>().contains(c)
}

/// Letters of the Latin script: ASCII, the Latin-1, Extended and Additional blocks, and full width.
fn is_latin(c: char) -> bool {
    c.is_ascii_alphabetic()
        || matches!(
            u32::from(c),
            0xC0..=0x24F | 0x1E00..=0x1EFF | 0x2C60..=0x2C7F | 0xA720..=0xA7FF | 0xAB30..=0xAB6F
                | 0xFF21..=0xFF3A | 0xFF41..=0xFF5A
        )
}
