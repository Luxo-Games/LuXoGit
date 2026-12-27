use chrono::{
    DateTime, FixedOffset, Local,
    format::{Item, StrftimeItems},
};
use serde::{Deserialize, Serialize};

pub const PRESETS: [&str; 4] = [
    "dd.mm.yyyy HH:mm",
    "yyyy-MM-dd HH:mm:ss",
    "MM/dd/yyyy hh:mm A",
    "ddd, d MMM yyyy 'at' H:mm",
];

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Relative,
    Calendar,
    #[default]
    #[serde(other)]
    Hybrid,
}

impl Mode {
    pub fn title(self) -> &'static str {
        match self {
            Self::Relative => "Relative",
            Self::Calendar => "Date and time",
            Self::Hybrid => "Hybrid",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dates {
    pub mode: Mode,
    pub days: u32,
    pub pattern: Pattern,
}

impl Default for Dates {
    fn default() -> Self {
        Self {
            mode: Mode::Hybrid,
            days: 7,
            pattern: Pattern::default(),
        }
    }
}

impl Dates {
    fn relative(&self, elapsed: i64) -> bool {
        self.mode == Mode::Relative
            || (self.mode == Mode::Hybrid && elapsed < i64::from(self.days) * 86_400)
    }

    fn unit(age: i64) -> (i64, &'static str) {
        match age {
            0..3600 => (60, "min"),
            3600..86400 => (3600, "hour"),
            _ => (86400, "day"),
        }
    }

    /// Seconds until the next visible label change. Hybrid cutoffs are
    /// whole days, so they always fall on one of these unit boundaries.
    pub fn next_change(&self, date: &DateTime<FixedOffset>, now: i64) -> Option<i64> {
        let elapsed = now - date.timestamp();
        if !self.relative(elapsed) {
            return None;
        }
        let age = elapsed.abs();
        let (unit, _) = Self::unit(age);
        Some(if age < 60 {
            60 - elapsed
        } else if elapsed < 0 {
            age % unit + 1
        } else {
            unit - age % unit
        })
    }

    pub fn label(&self, date: Option<&DateTime<FixedOffset>>, now: i64) -> String {
        let Some(date) = date else {
            return "Unknown".into();
        };
        let elapsed = now - date.timestamp();
        if !self.relative(elapsed) {
            return self
                .pattern
                .render(&date.with_timezone(&Local).fixed_offset());
        }
        let age = elapsed.abs();
        if age < 60 {
            return "just now".into();
        }
        let (scale, unit) = Self::unit(age);
        let n = age / scale;
        let unit = format!("{n} {unit}{}", if n == 1 || scale == 60 { "" } else { "s" });
        if elapsed < 0 {
            format!("in {unit}")
        } else {
            format!("{unit} ago")
        }
    }
}

/// Keep the editable spelling and compile its fields once. Chrono receives
/// only our own directives, with literal percent signs escaped.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub struct Pattern {
    pub source: String,
    items: Vec<Item<'static>>,
}

impl Default for Pattern {
    fn default() -> Self {
        Self::parse(PRESETS[0]).expect("built-in calendar pattern")
    }
}

impl From<String> for Pattern {
    fn from(value: String) -> Self {
        Self::parse(&value).unwrap_or_default()
    }
}

impl From<Pattern> for String {
    fn from(value: Pattern) -> String {
        value.source
    }
}

impl Pattern {
    pub fn parse(source: &str) -> Result<Self, String> {
        if source.trim().is_empty() {
            return Err("Enter a date or time pattern.".into());
        }
        let mut chars = source.chars().enumerate().peekable();
        let mut quote = None;
        let mut format = String::new();
        let mut fields = Vec::new();
        while let Some((pos, c)) = chars.next() {
            if c == '\'' {
                if chars.next_if(|&(_, next)| next == '\'').is_some() {
                    format.push('\'');
                } else if quote.is_some() {
                    quote = None;
                } else {
                    quote = Some(pos + 1);
                }
            } else if quote.is_none() && c.is_ascii_alphabetic() {
                let mut field = String::from(c);
                while chars.next_if(|&(_, next)| next == c).is_some() {
                    field.push(c);
                }
                fields.push((field, pos + 1, std::mem::take(&mut format)));
            } else {
                if c == '%' {
                    format.push('%');
                }
                format.push(c);
            }
        }
        if let Some(start) = quote {
            return Err(format!("Close the single quote at character {start}."));
        }
        if fields.is_empty() {
            return Err("Include a field such as dd or HH.".into());
        }
        let mut compiled = String::new();
        for (i, (field, pos, literal)) in fields.iter().enumerate() {
            compiled.push_str(literal);
            let minutes = (i > 0 && matches!(fields[i - 1].0.as_str(), "h" | "hh" | "H" | "HH"))
                || fields
                    .get(i + 1)
                    .is_some_and(|f| matches!(f.0.as_str(), "s" | "ss"));
            compiled.push_str(match field.as_str() {
                "d" => "%-d",
                "dd" => "%d",
                "ddd" => "%a",
                "dddd" => "%A",
                "m" if minutes => "%-M",
                "mm" if minutes => "%M",
                "M" | "m" => "%-m",
                "MM" | "mm" => "%m",
                "MMM" => "%b",
                "MMMM" => "%B",
                "yy" => "%y",
                "yyyy" => "%Y",
                "H" => "%-H",
                "HH" => "%H",
                "h" => "%-I",
                "hh" => "%I",
                "s" => "%-S",
                "ss" => "%S",
                "a" => "%P",
                "A" => "%p",
                "Z" => "%:z",
                _ => {
                    return Err(format!(
                        "Unknown field “{field}” at character {pos}. Quote literal words."
                    ));
                }
            });
        }
        compiled.push_str(&format);
        let items = StrftimeItems::new(&compiled)
            .parse_to_owned()
            .map_err(|_| "Invalid date pattern.".to_owned())?;
        Ok(Self {
            source: source.into(),
            items,
        })
    }

    pub fn render(&self, date: &DateTime<FixedOffset>) -> String {
        date.format_with_items(self.items.iter()).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn custom_fields_and_literals() {
        let timestamp = DateTime::parse_from_rfc3339("2026-11-05T23:07:05+00:00").unwrap();
        for (source, expected) in [
            ("dd.mm.yyyy HH:mm", "05.11.2026 23:07"),
            ("MM/dd/yyyy hh:mm:ss A", "11/05/2026 11:07:05 PM"),
            ("dddd d MMMM yyyy Z", "Thursday 5 November 2026 +00:00"),
            ("m:ss", "7:05"),
            ("ddd d MMM yy 'at' h:mm a", "Thu 5 Nov 26 at 11:07 pm"),
            ("H 'o''clock' m '' % M:s", "23 o'clock 7 ' % 11:5"),
        ] {
            assert_eq!(Pattern::parse(source).unwrap().render(&timestamp), expected);
        }
        for source in ["", "   ", "...", "'word'", "zz", "HH 'at", "hh mmm", "yyy"] {
            assert!(Pattern::parse(source).is_err(), "{source}");
        }
    }

    #[test]
    fn hybrid_uses_elapsed_time_before_rounding() {
        let now = DateTime::parse_from_rfc3339("2026-01-10T10:37:00Z")
            .unwrap()
            .timestamp();
        let mut dates = Dates::default();
        let date = |age| {
            DateTime::<Utc>::from_timestamp(now - age, 0)
                .unwrap()
                .fixed_offset()
        };
        assert_eq!(dates.label(None, now), "Unknown");
        for (age, expected) in [
            (60, "1 min ago"),
            (1800, "30 min ago"),
            (7380, "2 hours ago"),
            (-120, "in 2 min"),
            (604799, "6 days ago"),
            (-604800, "in 7 days"),
        ] {
            assert_eq!(dates.label(Some(&date(age)), now), expected);
        }
        for age in [604800, 604801] {
            let at = date(age);
            assert_eq!(dates.next_change(&at, now), None);
            assert_eq!(
                dates.label(Some(&at), now),
                at.with_timezone(&Local)
                    .format("%d.%m.%Y %H:%M")
                    .to_string()
            );
        }
        for (age, wait) in [
            (-120, 1),
            (-10, 70),
            (59, 1),
            (60, 60),
            (7380, 3420),
            (604740, 60),
        ] {
            let at = date(age);
            assert_eq!(dates.next_change(&at, now), Some(wait));
            let before = dates.label(Some(&at), now);
            assert_eq!(dates.label(Some(&at), now + wait - 1), before);
            assert_ne!(dates.label(Some(&at), now + wait), before);
        }
        dates.mode = Mode::Relative;
        assert_eq!(dates.label(Some(&date(604800)), now), "7 days ago");
        dates.mode = Mode::Hybrid;
        dates.days = 1;
        let at = DateTime::parse_from_rfc3339("2026-01-09T12:37:00+02:00").unwrap();
        assert_eq!(dates.label(Some(&at), now - 1), "23 hours ago");
        assert_eq!(
            dates.label(Some(&at), now),
            dates
                .pattern
                .render(&at.with_timezone(&Local).fixed_offset())
        );
    }
}
