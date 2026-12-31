use jiff::ZonedDateTime;
use jiff::civil::DateTime;
use jiff::tz::AmbiguousOffset;
use lyracord_api::{Host, Manifest, MessageSend, Permission, Plugin, PluginError, SiteId, Verdict};

use crate::Clock;
use crate::markdown::{self, Edit, Token};

/// Turns `` `14:30` `` and `` `2027-01-05 14:30` `` into Discord's timestamps.
///
/// A time without a date is today, also when it has passed. A time that the change to summer
/// time skips stays as typed. A time that the change back repeats means the first of the two.
pub struct SendTimestamps {
    manifest: Manifest,
    clock: Clock,
}

impl SendTimestamps {
    #[must_use]
    pub fn new(clock: Clock) -> Self {
        let manifest = crate::manifest(
            crate::id::BuiltIn::SendTimestamps,
            "SendTimestamps",
            "Turns a time in backticks, like `14:30` or `2027-01-05 14:30`, into a timestamp \
             that everyone sees in their own time zone. Use double backticks to keep the text.",
            SiteId::MessageSend,
            &[Permission::MessageSend, Permission::MessageEdit],
            vec![],
        );
        Self { manifest, clock }
    }
}

impl Plugin for SendTimestamps {
    fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    fn message_send(
        &mut self,
        _host: &dyn Host,
        event: &MessageSend,
    ) -> Result<Verdict<String>, PluginError> {
        let now = (self.clock)();
        let text = &event.text;
        let edits: Vec<Edit> = markdown::tokens(text)
            .into_iter()
            .filter_map(|token| match token {
                Token::Code { span, plain: true } => {
                    let typed = &text[span.start + 1..span.end - 1];
                    timestamp(typed, &now).map(|text| Edit { range: span, text })
                }
                Token::Code { plain: false, .. } | Token::Link { .. } => None,
            })
            .collect();
        Ok(markdown::apply(text, &edits).map_or(Verdict::Pass, Verdict::Replace))
    }
}

/// `HH:MM` or `YYYY-MM-DD HH:MM` in the time zone of `now`, as Discord writes an instant.
fn timestamp(typed: &str, now: &ZonedDateTime) -> Option<String> {
    let (date, time, style) = match typed.split_once(' ') {
        Some((date, time)) => (Some(date), time, 'f'),
        None => (None, typed, 't'),
    };
    let (year, month, day) = match date {
        Some(date) => {
            let (year, rest) = date.split_once('-')?;
            let (month, day) = rest.split_once('-')?;
            (
                number(year, 4..=4)?,
                number(month, 2..=2)?,
                number(day, 2..=2)?,
            )
        }
        None => {
            let today = now.date();
            (today.year(), today.month().into(), today.day().into())
        }
    };
    let (hour, minute) = time.split_once(':')?;
    let local = DateTime::new(
        year,
        month.try_into().ok()?,
        day.try_into().ok()?,
        number(hour, 1..=2)?.try_into().ok()?,
        number(minute, 2..=2)?.try_into().ok()?,
        0,
        0,
    )
    .ok()?;
    let instants = now.time_zone().to_ambiguous_zoned_datetime(local);
    let instant = match instants.offset() {
        AmbiguousOffset::Gap { .. } => return None,
        AmbiguousOffset::Unambiguous { .. } | AmbiguousOffset::Fold { .. } => {
            instants.earlier().ok()?
        }
    };
    Some(format!("<t:{}:{style}>", instant.timestamp().as_second()))
}

/// A number written with ASCII digits only, as many as `width` allows.
fn number(digits: &str, width: std::ops::RangeInclusive<usize>) -> Option<i16> {
    let fits = width.contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit());
    if fits { digits.parse().ok() } else { None }
}
