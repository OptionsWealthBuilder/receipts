//! THE CHAIN: per publication, receipts are numbered 1, 2, 3… and each names the one before. Given the receipts found
//! on chain (in any order), this says whether any is missing, repeated, or linked to the wrong predecessor.

use crate::memo::Memo;

/// A receipt as found on chain: its memo and its own transaction signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub memo: Memo,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// Receipts `from..=to` are missing.
    Gap { from: u64, to: u64 },
    /// More than one receipt carries this number.
    Repeated { seq: u64 },
    /// This receipt's `prev` is not the signature of the receipt before it.
    BrokenLink { seq: u64 },
    /// A receipt from another publication was handed in.
    OtherPublication { seq: u64, publication: String },
}

/// Every problem in one publication's chain; empty means 1..=n, each linked to the last.
pub fn check(publication: &str, found: &[Found]) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut mine: Vec<&Found> = Vec::new();
    for f in found {
        if f.memo.publication == publication {
            mine.push(f);
        } else {
            problems.push(Problem::OtherPublication { seq: f.memo.seq, publication: f.memo.publication.clone() });
        }
    }
    mine.sort_by_key(|f| f.memo.seq);
    let mut expected = 1u64;
    let mut prev: Option<&Found> = None;
    for f in mine {
        let seq = f.memo.seq;
        if let Some(p) = prev {
            if p.memo.seq == seq {
                if !problems.contains(&Problem::Repeated { seq }) {
                    problems.push(Problem::Repeated { seq });
                }
                continue;
            }
        }
        if seq > expected {
            problems.push(Problem::Gap { from: expected, to: seq - 1 });
        }
        let link_ok = match (seq, prev) {
            (1, _) => f.memo.prev.is_none(),
            (_, Some(p)) if p.memo.seq == seq - 1 => f.memo.prev.as_deref() == Some(p.signature.as_str()),
            // The predecessor is missing: already a gap; the link cannot be checked.
            _ => true,
        };
        if !link_ok {
            problems.push(Problem::BrokenLink { seq });
        }
        expected = seq + 1;
        prev = Some(f);
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::merkle::leaf_hash;

    fn sig(n: u8) -> String {
        bs58::encode([n; 64]).into_string()
    }

    /// A well-formed chain of `n` receipts; receipt k is signed sig(k).
    fn chain(n: u64) -> Vec<Found> {
        (1..=n)
            .map(|k| Found {
                memo: Memo { publication: "totd".into(), seq: k, root: leaf_hash(&k.to_string()), prev: (k > 1).then(|| sig((k - 1) as u8)) },
                signature: sig(k as u8),
            })
            .collect()
    }

    #[test]
    fn a_whole_chain_has_no_problems_in_any_order() {
        let mut c = chain(5);
        c.reverse();
        assert_eq!(check("totd", &c), vec![]);
        assert_eq!(check("totd", &[]), vec![]);
    }

    #[test]
    fn a_missing_receipt_shows_as_a_gap() {
        let mut c = chain(6);
        c.remove(2); // receipt 3
        c.remove(2); // receipt 4
        assert_eq!(check("totd", &c), vec![Problem::Gap { from: 3, to: 4 }]);
        let c = chain(3).into_iter().skip(1).collect::<Vec<_>>();
        assert_eq!(check("totd", &c), vec![Problem::Gap { from: 1, to: 1 }]);
    }

    #[test]
    fn a_repeat_and_a_wrong_link_are_named() {
        let mut c = chain(3);
        c.push(c[1].clone());
        assert_eq!(check("totd", &c), vec![Problem::Repeated { seq: 2 }]);
        let mut c = chain(3);
        c[2].memo.prev = Some(sig(99));
        assert_eq!(check("totd", &c), vec![Problem::BrokenLink { seq: 3 }]);
        let mut c = chain(2);
        c[0].memo.prev = Some(sig(42));
        assert_eq!(check("totd", &c), vec![Problem::BrokenLink { seq: 1 }]);
    }

    #[test]
    fn another_publication_is_not_counted_in_this_chain() {
        let mut c = chain(2);
        let mut other = chain(1).remove(0);
        other.memo.publication = "weekend".into();
        c.push(other);
        assert_eq!(check("totd", &c), vec![Problem::OtherPublication { seq: 1, publication: "weekend".into() }]);
    }
}
