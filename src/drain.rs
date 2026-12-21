//! THE SENDER. The publishing pipeline drops one file per publication into `<dir>/pending/` after it publishes; the
//! timer runs `owb-receipts drain`, which turns each into one memo transaction, in order, per publication.
//!
//! - A pending file: `{ "publication": "totd", "date": "2026-12-18", "records": ["OWB call v1\n…", …] }`. Every
//!   record must be a v1 canonical text (`canonical::parse_canonical`), or the file is set aside in `rejected/`.
//! - No records: no transaction (an empty publication proves nothing), the file is filed as sent.
//! - Before a transaction is sent its signature is written down as IN FLIGHT. The next run asks the chain about it:
//!   landed → filed; failed or expired unlanded → sent again under the same number. So a timeout never spends a
//!   number twice, and a crash between send and file never loses a receipt.
//! - A failure stops that publication's queue for this run (order is the chain) and nothing else; the next run
//!   retries. Nothing here can hold up a show: the pipeline only wrote a file.

use crate::canonical::parse_canonical;
use crate::merkle::{leaf_hash, root, to_hex};
use crate::memo::{encode, Memo};
use crate::rpc::{Cluster, Rpc, Status};
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pending {
    pub publication: String,
    pub date: String,
    pub records: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Tip {
    pub seq: u64,
    pub signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Inflight {
    pub pending_file: String,
    pub date: String,
    pub seq: u64,
    pub prev: Option<String>,
    pub root: String,
    pub memo: String,
    pub leaves: Vec<String>,
    pub signature: String,
    pub last_valid_block_height: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct State {
    pub chains: BTreeMap<String, Tip>,
    pub inflight: BTreeMap<String, Inflight>,
}

/// What is filed for each receipt, and what a reader verifies a call against. Fingerprints only.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Receipt {
    pub version: u32,
    pub cluster: String,
    pub publication: String,
    pub date: String,
    pub seq: u64,
    pub prev: Option<String>,
    pub root: String,
    pub memo: String,
    pub signature: String,
    /// Each call's leaf hash, in order: enough to prove any one call without the others' text.
    pub leaves: Vec<String>,
}

pub struct Dirs {
    pub pending: PathBuf,
    pub rejected: PathBuf,
    pub sent: PathBuf,
    pub receipts: PathBuf,
    pub state: PathBuf,
}

impl Dirs {
    pub fn new(base: &Path, cluster: Cluster) -> Dirs {
        let c = base.join(cluster.name());
        Dirs { pending: base.join("pending"), rejected: base.join("rejected"), sent: c.join("sent"), receipts: c.join("receipts"), state: c.join("state.json") }
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

fn load_state(d: &Dirs) -> Result<State, String> {
    match std::fs::read_to_string(&d.state) {
        Ok(t) => serde_json::from_str(&t).map_err(|e| format!("{}: {e}", d.state.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
        Err(e) => Err(format!("{}: {e}", d.state.display())),
    }
}

fn save_state(d: &Dirs, s: &State) -> Result<(), String> {
    write_atomic(&d.state, serde_json::to_string_pretty(s).unwrap().as_bytes())
}

fn move_into(file: &Path, dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let to = dir.join(file.file_name().ok_or("no file name")?);
    std::fs::rename(file, &to).map_err(|e| format!("{} → {}: {e}", file.display(), to.display()))
}

pub fn receipt_path(d: &Dirs, publication: &str, seq: u64) -> PathBuf {
    d.receipts.join(publication).join(format!("{seq:06}.json"))
}

/// Read and check a pending file; the reason when it cannot be sent.
pub fn read_pending(path: &Path) -> Result<Pending, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let p: Pending = serde_json::from_str(&text).map_err(|e| format!("not a pending receipt: {e}"))?;
    if !p.publication.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') || p.publication.is_empty() {
        return Err(format!("publication {:?} is not a slug", p.publication));
    }
    for (i, r) in p.records.iter().enumerate() {
        let call = parse_canonical(r).ok_or_else(|| format!("record {i} is not a v1 canonical call"))?;
        if call.date != p.date {
            return Err(format!("record {i} is dated {}, the publication {}", call.date, p.date));
        }
    }
    Ok(p)
}

fn file_receipt(d: &Dirs, cluster: Cluster, publication: &str, inf: &Inflight, state: &mut State, log: &mut Vec<String>) -> Result<(), String> {
    let r = Receipt {
        version: 1,
        cluster: cluster.name().into(),
        publication: publication.into(),
        date: inf.date.clone(),
        seq: inf.seq,
        prev: inf.prev.clone(),
        root: inf.root.clone(),
        memo: inf.memo.clone(),
        signature: inf.signature.clone(),
        leaves: inf.leaves.clone(),
    };
    write_atomic(&receipt_path(d, publication, inf.seq), serde_json::to_string_pretty(&r).unwrap().as_bytes())?;
    state.chains.insert(publication.into(), Tip { seq: inf.seq, signature: inf.signature.clone() });
    state.inflight.remove(publication);
    save_state(d, state)?;
    let pending = d.pending.join(&inf.pending_file);
    if pending.exists() {
        move_into(&pending, &d.sent)?;
    }
    log.push(format!("{publication} #{}: filed, {} call(s), {}", inf.seq, inf.leaves.len(), inf.signature));
    Ok(())
}

#[derive(Debug)]
pub struct Outcome {
    pub log: Vec<String>,
    pub failures: usize,
}

/// One pass over the queue. `wait` sleeps between confirmation polls (a no-op in tests).
pub fn drain(base: &Path, cluster: Cluster, key: &SigningKey, rpc: &dyn Rpc, polls: usize, wait: &dyn Fn()) -> Result<Outcome, String> {
    let d = Dirs::new(base, cluster);
    let genesis = rpc.genesis_hash()?;
    if genesis != cluster.genesis_hash() {
        return Err(format!("the RPC URL is not {} (genesis {genesis}); nothing sent", cluster.name()));
    }
    let mut state = load_state(&d)?;
    let mut log = Vec::new();
    let mut failures = 0;
    // Publications whose queue waits for the next run.
    let mut held: BTreeSet<String> = BTreeSet::new();

    // 1. What was sent and not yet filed.
    for (publication, inf) in state.inflight.clone() {
        match rpc.status(&inf.signature) {
            Ok(Status::Confirmed) => file_receipt(&d, cluster, &publication, &inf, &mut state, &mut log)?,
            Ok(Status::Failed(e)) => {
                log.push(format!("{publication} #{}: the chain refused it ({e}); sending again", inf.seq));
                state.inflight.remove(&publication);
                save_state(&d, &state)?;
            }
            Ok(Status::Unknown) => match rpc.block_height() {
                Ok(h) if h > inf.last_valid_block_height => {
                    log.push(format!("{publication} #{}: expired without landing; sending again", inf.seq));
                    state.inflight.remove(&publication);
                    save_state(&d, &state)?;
                }
                Ok(_) => {
                    log.push(format!("{publication} #{}: still in flight; next run", inf.seq));
                    held.insert(publication.clone());
                }
                Err(e) => {
                    log.push(format!("{publication} #{}: {e}; next run", inf.seq));
                    held.insert(publication.clone());
                    failures += 1;
                }
            },
            Err(e) => {
                log.push(format!("{publication} #{}: {e}; next run", inf.seq));
                held.insert(publication.clone());
                failures += 1;
            }
        }
    }

    // 2. The queue, oldest file first.
    let mut files: Vec<PathBuf> = match std::fs::read_dir(&d.pending) {
        Ok(rd) => rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().and_then(|x| x.to_str()) == Some("json")).collect(),
        Err(_) => Vec::new(),
    };
    files.sort();
    for path in files {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        if state.inflight.values().any(|i| i.pending_file == name) {
            continue;
        }
        let p = match read_pending(&path) {
            Ok(p) => p,
            Err(e) => {
                log.push(format!("{name}: {e}; set aside in rejected/"));
                move_into(&path, &d.rejected)?;
                failures += 1;
                continue;
            }
        };
        if held.contains(&p.publication) {
            continue;
        }
        if p.records.is_empty() {
            log.push(format!("{name}: no calls, so no receipt"));
            move_into(&path, &d.sent)?;
            continue;
        }
        let leaves: Vec<_> = p.records.iter().map(|r| leaf_hash(r)).collect();
        let tree_root = root(&leaves).expect("records are not empty");
        let tip = state.chains.get(&p.publication).cloned();
        let seq = tip.as_ref().map_or(1, |t| t.seq + 1);
        let prev = tip.map(|t| t.signature);
        let memo = encode(&Memo { publication: p.publication.clone(), seq, root: tree_root, prev: prev.clone() })?;
        let (blockhash, last_valid) = match rpc.latest_blockhash() {
            Ok(x) => x,
            Err(e) => {
                log.push(format!("{name}: {e}; next run"));
                held.insert(p.publication.clone());
                failures += 1;
                continue;
            }
        };
        let (tx, signature) = crate::tx::signed(key, &blockhash, &memo);
        let inf = Inflight {
            pending_file: name.clone(),
            date: p.date.clone(),
            seq,
            prev,
            root: to_hex(&tree_root),
            memo,
            leaves: leaves.iter().map(to_hex).collect(),
            signature: signature.clone(),
            last_valid_block_height: last_valid,
        };
        // Written down BEFORE it is sent.
        state.inflight.insert(p.publication.clone(), inf.clone());
        save_state(&d, &state)?;
        if let Err(e) = rpc.send(&tx) {
            log.push(format!("{} #{seq}: {e}; checked next run", p.publication));
            held.insert(p.publication.clone());
            failures += 1;
            continue;
        }
        let mut landed = false;
        for _ in 0..polls {
            match rpc.status(&signature) {
                Ok(Status::Confirmed) => {
                    landed = true;
                    break;
                }
                Ok(Status::Failed(_)) => break,
                _ => wait(),
            }
        }
        if landed {
            file_receipt(&d, cluster, &p.publication, &inf, &mut state, &mut log)?;
        } else {
            log.push(format!("{} #{seq}: sent, not confirmed yet; checked next run", p.publication));
            held.insert(p.publication.clone());
        }
    }
    Ok(Outcome { log, failures })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canonical::{canonical_text, Call};
    use crate::chain::{check, Found};
    use crate::memo::decode;
    use crate::rpc::TxFound;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        genesis: String,
        sent: RefCell<Vec<Vec<u8>>>,
        fail_send: RefCell<bool>,
        landed: RefCell<BTreeSet<String>>,
        /// Sent transactions land unless this is false.
        lands: RefCell<bool>,
        height: RefCell<u64>,
    }

    impl Fake {
        fn devnet() -> Fake {
            Fake { genesis: Cluster::Devnet.genesis_hash().into(), lands: RefCell::new(true), height: RefCell::new(100), ..Default::default() }
        }
    }

    impl Rpc for Fake {
        fn genesis_hash(&self) -> Result<String, String> {
            Ok(self.genesis.clone())
        }
        fn latest_blockhash(&self) -> Result<([u8; 32], u64), String> {
            Ok(([5u8; 32], *self.height.borrow() + 150))
        }
        fn block_height(&self) -> Result<u64, String> {
            Ok(*self.height.borrow())
        }
        fn send(&self, tx: &[u8]) -> Result<String, String> {
            self.sent.borrow_mut().push(tx.to_vec());
            let sig = bs58::encode(&tx[1..65]).into_string();
            if *self.lands.borrow() {
                self.landed.borrow_mut().insert(sig.clone());
            }
            if *self.fail_send.borrow() {
                return Err("timed out".into());
            }
            Ok(sig)
        }
        fn status(&self, signature: &str) -> Result<Status, String> {
            Ok(if self.landed.borrow().contains(signature) { Status::Confirmed } else { Status::Unknown })
        }
        fn transaction(&self, _: &str) -> Result<Option<TxFound>, String> {
            Ok(None)
        }
    }

    fn key() -> SigningKey {
        let mut seed = [0u8; 32];
        getrandom::getrandom(&mut seed).unwrap();
        SigningKey::from_bytes(&seed)
    }

    fn tmp() -> PathBuf {
        let mut n = [0u8; 8];
        getrandom::getrandom(&mut n).unwrap();
        let p = std::env::temp_dir().join(format!("owb-receipts-test-{}", to_hex(&leaf_hash(&format!("{n:?}")))[..12].to_string()));
        std::fs::create_dir_all(p.join("pending")).unwrap();
        p
    }

    fn record(date: &str, underlying: &str) -> String {
        canonical_text(&Call {
            date: date.into(),
            publication: "Trade of the Day".into(),
            underlying: underlying.into(),
            if_text: "it closes above 600".into(),
            then_text: "the next level is 605".into(),
            trade: "Sell the 595/590 put spread".into(),
        })
        .unwrap()
    }

    fn drop_pending(base: &Path, file: &str, publication: &str, date: &str, records: Vec<String>) {
        let p = Pending { publication: publication.into(), date: date.into(), records };
        std::fs::write(base.join("pending").join(file), serde_json::to_string(&p).unwrap()).unwrap();
    }

    fn receipts(base: &Path, publication: &str) -> Vec<Receipt> {
        let dir = Dirs::new(base, Cluster::Devnet).receipts.join(publication);
        let mut v: Vec<Receipt> = std::fs::read_dir(dir)
            .map(|rd| rd.filter_map(|e| e.ok()).map(|e| serde_json::from_str(&std::fs::read_to_string(e.path()).unwrap()).unwrap()).collect())
            .unwrap_or_default();
        v.sort_by_key(|r| r.seq);
        v
    }

    #[test]
    fn one_transaction_per_publication_numbered_and_chained() {
        let base = tmp();
        let rpc = Fake::devnet();
        drop_pending(&base, "totd-2026-12-17.json", "totd", "2026-12-17", vec![record("2026-12-17", "SPY")]);
        drop_pending(&base, "totd-2026-12-18.json", "totd", "2026-12-18", vec![record("2026-12-18", "QQQ"), record("2026-12-18", "IWM"), record("2026-12-18", "XLE")]);
        drop_pending(&base, "weekend-2026-12-19.json", "weekend", "2026-12-19", vec![record("2026-12-19", "SPY")]);
        let out = drain(&base, Cluster::Devnet, &key(), &rpc, 3, &|| {}).unwrap();
        assert_eq!(out.failures, 0, "{:?}", out.log);
        assert_eq!(rpc.sent.borrow().len(), 3);
        let totd = receipts(&base, "totd");
        assert_eq!(totd.iter().map(|r| r.seq).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(totd[1].prev.as_deref(), Some(totd[0].signature.as_str()));
        assert_eq!(totd[1].leaves.len(), 3);
        let found: Vec<Found> = totd.iter().map(|r| Found { memo: decode(&r.memo).unwrap(), signature: r.signature.clone() }).collect();
        assert_eq!(check("totd", &found), vec![]);
        assert_eq!(receipts(&base, "weekend")[0].seq, 1);
        assert_eq!(std::fs::read_dir(base.join("pending")).unwrap().count(), 0);
    }

    #[test]
    fn an_empty_publication_sends_nothing() {
        let base = tmp();
        let rpc = Fake::devnet();
        drop_pending(&base, "premarket-2026-12-18.json", "premarket", "2026-12-18", vec![]);
        let out = drain(&base, Cluster::Devnet, &key(), &rpc, 3, &|| {}).unwrap();
        assert!(rpc.sent.borrow().is_empty());
        assert!(receipts(&base, "premarket").is_empty());
        assert!(out.log[0].contains("no calls"));
    }

    #[test]
    fn a_failed_send_is_retried_next_run_without_spending_a_number_twice() {
        let base = tmp();
        let k = key();
        let rpc = Fake::devnet();
        *rpc.fail_send.borrow_mut() = true;
        *rpc.lands.borrow_mut() = false;
        drop_pending(&base, "totd-2026-12-18.json", "totd", "2026-12-18", vec![record("2026-12-18", "SPY")]);
        drop_pending(&base, "totd-2026-12-19.json", "totd", "2026-12-19", vec![record("2026-12-19", "SPY")]);
        let out = drain(&base, Cluster::Devnet, &k, &rpc, 3, &|| {}).unwrap();
        assert_eq!(out.failures, 1);
        assert_eq!(rpc.sent.borrow().len(), 1, "the second waits behind the first");
        assert!(receipts(&base, "totd").is_empty());
        // Next run, still unseen and not expired: it waits, sends nothing new.
        *rpc.fail_send.borrow_mut() = false;
        drain(&base, Cluster::Devnet, &k, &rpc, 3, &|| {}).unwrap();
        assert_eq!(rpc.sent.borrow().len(), 1);
        // The blockhash expires unlanded: sent again under the same number, then the next.
        *rpc.height.borrow_mut() = 10_000;
        *rpc.lands.borrow_mut() = true;
        let out = drain(&base, Cluster::Devnet, &k, &rpc, 3, &|| {}).unwrap();
        assert_eq!(out.failures, 0, "{:?}", out.log);
        let r = receipts(&base, "totd");
        assert_eq!(r.iter().map(|r| r.seq).collect::<Vec<_>>(), vec![1, 2]);
    }

    #[test]
    fn a_send_that_timed_out_but_landed_is_filed_not_resent() {
        let base = tmp();
        let k = key();
        let rpc = Fake::devnet();
        *rpc.fail_send.borrow_mut() = true; // the answer is lost, the transaction lands
        drop_pending(&base, "totd-2026-12-18.json", "totd", "2026-12-18", vec![record("2026-12-18", "SPY")]);
        drain(&base, Cluster::Devnet, &k, &rpc, 3, &|| {}).unwrap();
        assert!(receipts(&base, "totd").is_empty());
        *rpc.fail_send.borrow_mut() = false;
        drain(&base, Cluster::Devnet, &k, &rpc, 3, &|| {}).unwrap();
        assert_eq!(rpc.sent.borrow().len(), 1);
        assert_eq!(receipts(&base, "totd").len(), 1);
    }

    #[test]
    fn a_record_that_is_not_canonical_is_set_aside_and_the_chain_does_not_move() {
        let base = tmp();
        let rpc = Fake::devnet();
        drop_pending(&base, "totd-2026-12-18.json", "totd", "2026-12-18", vec![record("2026-12-18", "SPY").replace("if: it", "if:  it")]);
        drop_pending(&base, "totd-2026-12-19.json", "totd", "2026-12-19", vec![record("2026-12-18", "SPY")]);
        let out = drain(&base, Cluster::Devnet, &key(), &rpc, 3, &|| {}).unwrap();
        assert_eq!(out.failures, 2);
        assert!(rpc.sent.borrow().is_empty());
        assert_eq!(std::fs::read_dir(base.join("rejected")).unwrap().count(), 2);
    }

    #[test]
    fn another_clusters_rpc_url_sends_nothing() {
        let base = tmp();
        let mut rpc = Fake::devnet();
        rpc.genesis = Cluster::Mainnet.genesis_hash().into();
        drop_pending(&base, "totd-2026-12-18.json", "totd", "2026-12-18", vec![record("2026-12-18", "SPY")]);
        assert!(drain(&base, Cluster::Devnet, &key(), &rpc, 3, &|| {}).unwrap_err().contains("not devnet"));
        assert!(rpc.sent.borrow().is_empty());
    }
}
