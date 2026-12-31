use lyracord_api::{
    ChoiceOption, Host, Manifest, Permission, Plugin, PluginError, SettingKind, SiteId, UploadName,
    Verdict,
};

use crate::{Clock, Random};

mod types;

const NAME: &str = "AnonymiseFileNames";
const STYLE: &str = "style";
const STYLE_LABEL: &str = "New name";
const RANDOM_INSTEAD: &str = "uploads get random names until it is fixed";
const WORD: &str = "word";
const WORD_LABEL: &str = "Word";
const WORD_LENGTH: usize = 32;
const RANDOM_LENGTH: usize = 8;
/// Discord hides an upload as a spoiler when its name starts with this.
const SPOILER: &str = "SPOILER_";
const EXTENSION_LENGTH: usize = 20;
/// Words before a dot that start a person's name, not a file's.
const TITLES: &[&str] = &[
    "dr", "prof", "mr", "mrs", "ms", "mx", "m", "mme", "mlle", "sr", "sra", "jr", "st", "rev",
    "hr", "fr", "frau", "herr", "dott", "sig", "sir", "dame", "lady", "lord",
];

enum Style {
    Random,
    Fixed(String),
    Timestamp,
}

/// Replaces the name of an uploaded file and keeps its extension.
pub struct AnonymiseFileNames {
    manifest: Manifest,
    style: Style,
    clock: Clock,
    random: Random,
}

impl AnonymiseFileNames {
    #[must_use]
    pub fn new(clock: Clock, random: Random) -> Self {
        let option = |value: &str, label: &str| ChoiceOption {
            value: value.to_owned(),
            label: label.to_owned(),
        };
        let style = crate::setting(
            STYLE,
            STYLE_LABEL,
            "What an uploaded file is called.",
            SettingKind::Choice {
                default: "random".to_owned(),
                options: vec![
                    option("random", "Random characters"),
                    option("fixed", "A fixed word"),
                    option("timestamp", "Upload time"),
                ],
            },
        );
        let word = crate::setting(
            WORD,
            WORD_LABEL,
            "The name for \"A fixed word\": letters, digits, spaces, - and _.",
            SettingKind::Text {
                default: "file".to_owned(),
            },
        );
        let manifest = crate::manifest(
            crate::id::BuiltIn::AnonymiseFileNames,
            NAME,
            "Renames files before you upload them. The extension and the spoiler mark stay.",
            SiteId::UploadName,
            &[Permission::UploadName],
            vec![style, word],
        );
        Self {
            manifest,
            style: Style::Random,
            clock,
            random,
        }
    }

    /// Reads the style. A setting that cannot be used gives random names, so that a typo never
    /// uploads the original name.
    fn load(&mut self, host: &dyn Host) {
        self.style = match crate::text_setting(host, STYLE).as_deref() {
            Some("random") => Style::Random,
            Some("timestamp") => Style::Timestamp,
            Some("fixed") => match crate::text_setting(host, WORD).and_then(fixed_word) {
                Some(word) => Style::Fixed(word),
                None => {
                    crate::warn(host, NAME, WORD_LABEL, RANDOM_INSTEAD);
                    Style::Random
                }
            },
            Some(_) | None => {
                crate::warn(host, NAME, STYLE_LABEL, RANDOM_INSTEAD);
                Style::Random
            }
        };
    }

    fn new_stem(&mut self) -> String {
        match &self.style {
            Style::Random => random_stem((self.random)()),
            Style::Fixed(word) => word.clone(),
            Style::Timestamp => (self.clock)().timestamp().as_millisecond().to_string(),
        }
    }
}

/// Lowercase letters and digits, the lowest base-36 digit of `bits` first.
fn random_stem(mut bits: u64) -> String {
    std::iter::from_fn(|| {
        let digit = u32::try_from(bits % 36).ok()?;
        bits /= 36;
        char::from_digit(digit, 36)
    })
    .take(RANDOM_LENGTH)
    .collect()
}

/// A word that cannot name a folder, add an extension or disguise one.
fn fixed_word(word: String) -> Option<String> {
    let plain = word
        .chars()
        .all(|c| c.is_alphanumeric() || " -_".contains(c));
    (plain && !word.trim().is_empty() && word.chars().count() <= WORD_LENGTH).then_some(word)
}

/// What a new name keeps of the old one: its type, from the last dot on.
///
/// 1. When the word right before the last dot is a title such as `Dr` or `Prof`, the new name has
///    no ending: `Consultation with Dr.Avi` and `Dr.png` lose it, `Dr.Avi.pdf` keeps `.pdf`.
/// 2. A type in [`types::SINGLE`] or [`types::DOUBLE`], such as `.Jpg` or `.tar.Gz`, stays in the
///    spelling typed, whatever its case and the rest of the name.
/// 3. A type in [`types::ALSO_NAMES`] stays in the same way, except that in a name with spaces it
///    must be written all in lower or all in upper case: `holiday video.avi` and
///    `HOLIDAY VIDEO.AVI` keep it, `Consultation with Avi.Avi` does not.
/// 4. Another ending stays only when the whole name has no space and the ending has 1 to 20
///    letters or digits of any script or `+ - _ ~`, none of them upper case. So
///    `.sublime-workspace` and `.文档` stay, while `Dr. Smith notes` and `Dr.LI` get no ending.
/// 5. Otherwise the new name has no ending. A dot at the start only hides a file.
///
/// What the rules cannot tell apart: a lower-case word after a dot, such as `meeting.smith` in a
/// name without spaces or `lunch with.avi` for a listed type, stays as if it were a type; so does
/// a listed type in any case in a name without spaces, such as `lunch.Avi`. `lunch with dr.avi`
/// loses it by rule 1.
fn extension(name: &str) -> &str {
    let visible = name.trim_start_matches('.');
    let Some(dot) = visible.rfind('.') else {
        return "";
    };
    let (stem, last) = (&visible[..dot], &visible[dot + 1..]);
    let after_title = stem
        .rsplit(|c: char| !c.is_alphanumeric())
        .next()
        .is_some_and(|word| TITLES.iter().any(|title| title.eq_ignore_ascii_case(word)));
    if after_title {
        return "";
    }
    if let Some(inner) = stem.rfind('.')
        && types::DOUBLE
            .iter()
            .any(|pair| pair.eq_ignore_ascii_case(&visible[inner + 1..]))
    {
        return &visible[inner..];
    }
    let spaced = visible.chars().any(char::is_whitespace);
    let one_case = last == last.to_ascii_lowercase() || last == last.to_ascii_uppercase();
    let listed = types::SINGLE
        .iter()
        .any(|one| one.eq_ignore_ascii_case(last))
        || (types::ALSO_NAMES
            .iter()
            .any(|one| one.eq_ignore_ascii_case(last))
            && (one_case || !spaced));
    if listed || (!spaced && is_plausible_type(last)) {
        &visible[dot..]
    } else {
        ""
    }
}

/// Rule 4 of [`extension`], apart from the spaces.
fn is_plausible_type(ending: &str) -> bool {
    let length = ending.chars().take(EXTENSION_LENGTH + 1).count();
    let characters = ending.chars().all(|c| {
        (c.is_alphanumeric() || "+-_~".contains(c)) && c.to_lowercase().eq(std::iter::once(c))
    });
    (1..=EXTENSION_LENGTH).contains(&length) && characters
}

impl Plugin for AnonymiseFileNames {
    fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    fn enable(&mut self, host: &dyn Host) -> Result<(), PluginError> {
        self.load(host);
        Ok(())
    }

    fn settings_changed(&mut self, host: &dyn Host) -> Result<(), PluginError> {
        self.load(host);
        Ok(())
    }

    fn upload_name(
        &mut self,
        _host: &dyn Host,
        event: &UploadName,
    ) -> Result<Verdict<String>, PluginError> {
        let (spoiler, name) = match event.name.strip_prefix(SPOILER) {
            Some(rest) => (SPOILER, rest),
            None => ("", event.name.as_str()),
        };
        let stem = self.new_stem();
        Ok(Verdict::Replace(format!(
            "{spoiler}{stem}{}",
            extension(name)
        )))
    }
}
