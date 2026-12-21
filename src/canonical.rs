//! THE CANONICAL TEXT OF A CALL. A call is hashed as exactly these bytes, so anyone holding the call as published can
//! rebuild them and check the receipt. The format is fixed by version line: a change of format is a new version, never
//! an edit of v1.
//!
//! ```text
//! OWB call v1
//! date: 2026-12-18
//! publication: Trade of the Day
//! underlying: SPY
//! if: SPY closes above 600
//! then: the next resistance is 605
//! trade: Sell the 595/590 put spread, Jan 16
//! ```
//!
//! Each field is trimmed and every run of whitespace (spaces, tabs, line breaks) becomes one space. Lines end in LF,
//! and the text ends in one LF. The text is UTF-8 as given: no case folding (the underlying is upper-cased) and no
//! Unicode normalization. The pipeline's builder (`receiptRecord.ts`) writes the same bytes; `fixtures/canonical.json`
//! holds both to one set of cases.

use serde::{Deserialize, Serialize};

pub const VERSION_LINE: &str = "OWB call v1";

/// One call as a publication states it. Only the call: no account, position, figure or identifier belongs here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    pub date: String,
    pub publication: String,
    pub underlying: String,
    #[serde(rename = "if")]
    pub if_text: String,
    #[serde(rename = "then")]
    pub then_text: String,
    pub trade: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    Date(String),
    Empty(&'static str),
    Underlying(String),
    Control(&'static str),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallError::Date(d) => write!(f, "date must be YYYY-MM-DD, got {d:?}"),
            CallError::Empty(field) => write!(f, "{field} is empty"),
            CallError::Underlying(u) => write!(f, "underlying {u:?} is not a ticker"),
            CallError::Control(field) => write!(f, "{field} holds a control character"),
        }
    }
}

/// Trim, and fold every run of whitespace into one space.
pub fn fold(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn valid_date(d: &str) -> bool {
    let b = d.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    if !b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit()) {
        return false;
    }
    let m: u32 = d[5..7].parse().unwrap_or(0);
    let day: u32 = d[8..10].parse().unwrap_or(0);
    (1..=12).contains(&m) && (1..=31).contains(&day)
}

fn valid_underlying(u: &str) -> bool {
    !u.is_empty()
        && u.len() <= 12
        && u.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, '.' | '/' | '^' | '-'))
}

/// The canonical bytes of one call, or why it cannot be a call.
pub fn canonical_text(c: &Call) -> Result<String, CallError> {
    let date = fold(&c.date);
    if !valid_date(&date) {
        return Err(CallError::Date(c.date.clone()));
    }
    let underlying = fold(&c.underlying).to_ascii_uppercase();
    if !valid_underlying(&underlying) {
        return Err(CallError::Underlying(c.underlying.clone()));
    }
    let mut fields: Vec<(&'static str, String)> = vec![("date", date), ("publication", fold(&c.publication)), ("underlying", underlying)];
    fields.push(("if", fold(&c.if_text)));
    fields.push(("then", fold(&c.then_text)));
    fields.push(("trade", fold(&c.trade)));
    let mut out = String::from(VERSION_LINE);
    out.push('\n');
    for (name, value) in fields {
        if value.is_empty() {
            return Err(CallError::Empty(name));
        }
        if value.chars().any(|ch| ch.is_control()) {
            return Err(CallError::Control(name));
        }
        out.push_str(name);
        out.push_str(": ");
        out.push_str(&value);
        out.push('\n');
    }
    Ok(out)
}

/// Read a canonical text back into its call; `None` unless the text is EXACTLY what `canonical_text` writes for it.
/// The sender refuses a record that fails this, so a builder that drifted from v1 sends nothing rather than a receipt
/// nobody can reproduce.
pub fn parse_canonical(text: &str) -> Option<Call> {
    let body = text.strip_suffix('\n')?;
    let mut lines = body.split('\n');
    if lines.next()? != VERSION_LINE {
        return None;
    }
    let mut field = |name: &str| -> Option<String> { lines.next()?.strip_prefix(name)?.strip_prefix(": ").map(str::to_string) };
    let c = Call {
        date: field("date")?,
        publication: field("publication")?,
        underlying: field("underlying")?,
        if_text: field("if")?,
        then_text: field("then")?,
        trade: field("trade")?,
    };
    if lines.next().is_some() {
        return None;
    }
    (canonical_text(&c).ok()? == text).then_some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_back_only_its_own_text() {
        let t = canonical_text(&call()).unwrap();
        assert_eq!(canonical_text(&parse_canonical(&t).unwrap()).unwrap(), t);
        assert_eq!(parse_canonical(&t.replace("if: SPY", "if:  SPY")), None);
        assert_eq!(parse_canonical(t.trim_end()), None);
        assert_eq!(parse_canonical(&t.replace("OWB call v1", "OWB call v2")), None);
        assert_eq!(parse_canonical(&format!("{t}extra: 1\n")), None);
    }

    fn call() -> Call {
        Call {
            date: "2026-12-18".into(),
            publication: "Trade of the Day".into(),
            underlying: "spy".into(),
            if_text: "  SPY closes\n above 600 ".into(),
            then_text: "the next\tresistance is 605".into(),
            trade: "Sell the 595/590 put spread, Jan 16".into(),
        }
    }

    #[test]
    fn the_text_is_fixed_line_by_line() {
        assert_eq!(
            canonical_text(&call()).unwrap(),
            "OWB call v1\ndate: 2026-12-18\npublication: Trade of the Day\nunderlying: SPY\nif: SPY closes above 600\nthen: the next resistance is 605\ntrade: Sell the 595/590 put spread, Jan 16\n"
        );
    }

    #[test]
    fn whitespace_differences_hash_the_same() {
        let mut b = call();
        b.if_text = "SPY closes above 600".into();
        b.then_text = "the next resistance   is 605".into();
        assert_eq!(canonical_text(&call()), canonical_text(&b));
    }

    #[test]
    fn a_word_changed_is_a_different_text() {
        let mut b = call();
        b.trade = "Sell the 595/585 put spread, Jan 16".into();
        assert_ne!(canonical_text(&call()), canonical_text(&b));
    }

    #[test]
    fn refuses_what_is_not_a_call() {
        let mut c = call();
        c.date = "12/18/2026".into();
        assert!(matches!(canonical_text(&c), Err(CallError::Date(_))));
        let mut c = call();
        c.date = "2026-13-01".into();
        assert!(matches!(canonical_text(&c), Err(CallError::Date(_))));
        let mut c = call();
        c.then_text = "   ".into();
        assert_eq!(canonical_text(&c), Err(CallError::Empty("then")));
        let mut c = call();
        c.underlying = "S P Y".into();
        assert!(matches!(canonical_text(&c), Err(CallError::Underlying(_))));
        let mut c = call();
        c.trade = "Sell\u{7}it".into();
        assert_eq!(canonical_text(&c), Err(CallError::Control("trade")));
    }

    #[test]
    fn index_and_future_roots_are_tickers() {
        for u in ["^SPX", "/ES", "BRK.B", "ES-MINI"] {
            let mut c = call();
            c.underlying = u.into();
            assert!(canonical_text(&c).is_ok(), "{u}");
        }
    }
}
