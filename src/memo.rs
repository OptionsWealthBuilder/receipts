//! THE MEMO: what goes on chain, and nothing else. One line, plain ASCII:
//!
//! ```text
//! OWB receipt v1|pub=totd|seq=12|root=<64 hex>|prev=<base58 signature of receipt 11, or "-" for the first>
//! ```
//!
//! The root fingerprints the calls; the publication and the sequence number say which receipt it is; `prev` chains it
//! to the one before, so a missing receipt shows as a gap. No figure, name, account or identifier is ever in it.

use crate::merkle::{from_hex, to_hex, Hash};

pub const PREFIX: &str = "OWB receipt v1";
/// The memo program logs and accepts far more; staying well under one packet's room keeps the transaction small.
pub const MAX_MEMO_BYTES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Memo {
    pub publication: String,
    pub seq: u64,
    pub root: Hash,
    /// The previous receipt's transaction signature (base58); `None` for the first.
    pub prev: Option<String>,
}

fn slug_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 24 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn signature_ok(s: &str) -> bool {
    matches!(bs58::decode(s).into_vec(), Ok(v) if v.len() == 64)
}

pub fn encode(m: &Memo) -> Result<String, String> {
    if !slug_ok(&m.publication) {
        return Err(format!("publication {:?} is not a slug", m.publication));
    }
    if m.seq == 0 {
        return Err("sequence numbers start at 1".into());
    }
    if m.seq == 1 && m.prev.is_some() {
        return Err("receipt 1 has no previous receipt".into());
    }
    if m.seq > 1 && m.prev.is_none() {
        return Err(format!("receipt {} must name the previous receipt", m.seq));
    }
    if let Some(p) = &m.prev {
        if !signature_ok(p) {
            return Err("prev is not a transaction signature".into());
        }
    }
    let s = format!(
        "{PREFIX}|pub={}|seq={}|root={}|prev={}",
        m.publication,
        m.seq,
        to_hex(&m.root),
        m.prev.as_deref().unwrap_or("-")
    );
    if s.len() > MAX_MEMO_BYTES {
        return Err("memo too long".into());
    }
    Ok(s)
}

pub fn decode(s: &str) -> Option<Memo> {
    let mut parts = s.split('|');
    if parts.next()? != PREFIX {
        return None;
    }
    let mut take = |key: &str| -> Option<String> { parts.next()?.strip_prefix(key).map(str::to_string) };
    let publication = take("pub=")?;
    let seq: u64 = take("seq=")?.parse().ok()?;
    let root = from_hex(&take("root=")?)?;
    let prev_raw = take("prev=")?;
    if parts.next().is_some() {
        return None;
    }
    let prev = if prev_raw == "-" { None } else { Some(prev_raw) };
    let m = Memo { publication, seq, root, prev };
    // Decode only what encode would write.
    (encode(&m).ok()? == s).then_some(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::merkle::leaf_hash;

    fn sig() -> String {
        bs58::encode([7u8; 64]).into_string()
    }

    #[test]
    fn round_trips_the_first_and_a_later_receipt() {
        let first = Memo { publication: "totd".into(), seq: 1, root: leaf_hash("a"), prev: None };
        let s = encode(&first).unwrap();
        assert!(s.starts_with("OWB receipt v1|pub=totd|seq=1|root="));
        assert!(s.ends_with("|prev=-"));
        assert_eq!(decode(&s), Some(first));
        let later = Memo { publication: "weekend".into(), seq: 9, root: leaf_hash("b"), prev: Some(sig()) };
        assert_eq!(decode(&encode(&later).unwrap()), Some(later));
    }

    #[test]
    fn the_memo_holds_only_the_fingerprint_and_the_chain() {
        let m = Memo { publication: "premarket".into(), seq: 3, root: leaf_hash("calls"), prev: Some(sig()) };
        let s = encode(&m).unwrap();
        assert_eq!(s.split('|').count(), 5);
        assert!(s.len() <= MAX_MEMO_BYTES);
        assert!(s.is_ascii());
    }

    #[test]
    fn refuses_a_broken_chain_link_or_a_bad_slug() {
        let root = leaf_hash("x");
        assert!(encode(&Memo { publication: "totd".into(), seq: 0, root, prev: None }).is_err());
        assert!(encode(&Memo { publication: "totd".into(), seq: 2, root, prev: None }).is_err());
        assert!(encode(&Memo { publication: "totd".into(), seq: 1, root, prev: Some(sig()) }).is_err());
        assert!(encode(&Memo { publication: "Trade of the Day".into(), seq: 1, root, prev: None }).is_err());
        assert!(encode(&Memo { publication: "totd".into(), seq: 2, root, prev: Some("not-base58-0OIl".into()) }).is_err());
    }

    #[test]
    fn decodes_nothing_else() {
        assert_eq!(decode("hello"), None);
        assert_eq!(decode("OWB receipt v1|pub=totd|seq=1|root=zz|prev=-"), None);
        let ok = encode(&Memo { publication: "totd".into(), seq: 1, root: leaf_hash("a"), prev: None }).unwrap();
        assert_eq!(decode(&format!("{ok}|extra=1")), None);
        assert_eq!(decode(&ok.replace("seq=1", "seq=01")), None);
    }
}
