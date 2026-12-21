//! VERIFY: one call's text and its publication's receipt → was this call in it, and when did the chain see it.
//! Offline it checks the Merkle proof and the memo; online it also reads the transaction and its block time.

use crate::canonical::parse_canonical;
use crate::drain::Receipt;
use crate::memo::decode;
use crate::merkle::{from_hex, leaf_hash, proof, root, verify};
use crate::rpc::Rpc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    pub index: usize,
    pub of: usize,
    /// From the chain; `None` offline.
    pub block_time: Option<i64>,
}

pub fn verify_call(text: &str, r: &Receipt, rpc: Option<&dyn Rpc>) -> Result<Verified, String> {
    let call = parse_canonical(text).ok_or("the text is not a v1 canonical call (see README: The canonical text)")?;
    if call.date != r.date {
        return Err(format!("the call is dated {}, the receipt {}", call.date, r.date));
    }
    let leaves = r.leaves.iter().map(|h| from_hex(h).ok_or("a leaf in the receipt is not a hash")).collect::<Result<Vec<_>, _>>()?;
    let expected = from_hex(&r.root).ok_or("the receipt's root is not a hash")?;
    if root(&leaves) != Some(expected) {
        return Err("the receipt's leaves do not make its root".into());
    }
    let leaf = leaf_hash(text);
    let index = leaves.iter().position(|l| *l == leaf).ok_or("this call is not in the receipt")?;
    let steps = proof(&leaves, index).expect("the index is in range");
    if !verify(&leaf, &steps, &expected) {
        return Err("the proof does not reach the root".into());
    }
    let memo = decode(&r.memo).ok_or("the receipt's memo is not a v1 memo")?;
    if memo.root != expected || memo.seq != r.seq || memo.publication != r.publication || memo.prev != r.prev {
        return Err("the memo does not match the receipt".into());
    }
    let block_time = match rpc {
        None => None,
        Some(rpc) => {
            let tx = rpc.transaction(&r.signature)?.ok_or("the chain has no such transaction")?;
            if !tx.memos.iter().any(|m| m == &r.memo) {
                return Err("the transaction's memo is not this receipt's".into());
            }
            tx.block_time
        }
    };
    Ok(Verified { index, of: leaves.len(), block_time })
}

/// "2026-12-18 14:32:05 UTC" from Unix seconds (proleptic Gregorian; no time zone database needed for UTC).
pub fn utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canonical::{canonical_text, Call};
    use crate::memo::{encode, Memo};
    use crate::merkle::to_hex;
    use crate::rpc::{Status, TxFound};

    fn text(u: &str) -> String {
        canonical_text(&Call {
            date: "2026-12-18".into(),
            publication: "Weekend Edition".into(),
            underlying: u.into(),
            if_text: "it holds the low".into(),
            then_text: "the range stays".into(),
            trade: "Sell the iron condor".into(),
        })
        .unwrap()
    }

    fn receipt(texts: &[String]) -> Receipt {
        let leaves: Vec<_> = texts.iter().map(|t| leaf_hash(t)).collect();
        let r = root(&leaves).unwrap();
        let memo = encode(&Memo { publication: "weekend".into(), seq: 1, root: r, prev: None }).unwrap();
        Receipt {
            version: 1,
            cluster: "devnet".into(),
            publication: "weekend".into(),
            date: "2026-12-18".into(),
            seq: 1,
            prev: None,
            root: to_hex(&r),
            memo,
            signature: bs58::encode([1u8; 64]).into_string(),
            leaves: leaves.iter().map(to_hex).collect(),
        }
    }

    struct Chain(Option<TxFound>);
    impl Rpc for Chain {
        fn genesis_hash(&self) -> Result<String, String> { unreachable!() }
        fn latest_blockhash(&self) -> Result<([u8; 32], u64), String> { unreachable!() }
        fn block_height(&self) -> Result<u64, String> { unreachable!() }
        fn send(&self, _: &[u8]) -> Result<String, String> { unreachable!() }
        fn status(&self, _: &str) -> Result<Status, String> { unreachable!() }
        fn transaction(&self, _: &str) -> Result<Option<TxFound>, String> { Ok(self.0.clone()) }
    }

    #[test]
    fn each_call_proves_offline_and_online_with_its_block_time() {
        let texts = vec![text("SPY"), text("QQQ"), text("IWM")];
        let r = receipt(&texts);
        assert_eq!(verify_call(&texts[2], &r, None).unwrap(), Verified { index: 2, of: 3, block_time: None });
        let chain = Chain(Some(TxFound { block_time: Some(1_797_604_325), memos: vec![r.memo.clone()] }));
        assert_eq!(verify_call(&texts[0], &r, Some(&chain)).unwrap().block_time, Some(1_797_604_325));
    }

    #[test]
    fn a_changed_call_a_doctored_receipt_or_a_missing_transaction_fails() {
        let texts = vec![text("SPY"), text("QQQ")];
        let r = receipt(&texts);
        assert!(verify_call(&text("DIA"), &r, None).unwrap_err().contains("not in the receipt"));
        let mut bad = r.clone();
        bad.leaves[1] = to_hex(&leaf_hash("other"));
        assert!(verify_call(&texts[0], &bad, None).unwrap_err().contains("do not make its root"));
        let mut bad = r.clone();
        bad.seq = 2;
        assert!(verify_call(&texts[0], &bad, None).unwrap_err().contains("memo does not match"));
        assert!(verify_call(&texts[0], &r, Some(&Chain(None))).unwrap_err().contains("no such transaction"));
        let other = Chain(Some(TxFound { block_time: Some(1), memos: vec!["OWB receipt v1|something else".into()] }));
        assert!(verify_call(&texts[0], &r, Some(&other)).unwrap_err().contains("not this receipt"));
    }

    #[test]
    fn utc_dates() {
        assert_eq!(utc(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(utc(1_797_604_325), "2026-12-18 14:32:05 UTC");
        assert_eq!(utc(951_782_400), "2000-02-29 00:00:00 UTC");
    }
}
