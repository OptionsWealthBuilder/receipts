//! JSON-RPC to a hosted Solana endpoint (OWB_RECEIPTS_RPC_URL). A trait, so the sender and the verifier are tested
//! against a fake and nothing in a test touches a network.

use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cluster {
    Devnet,
    Mainnet,
}

impl Cluster {
    /// OWB_RECEIPTS: "devnet" or "mainnet"; anything else (or unset) means receipts are off.
    pub fn from_env_value(v: Option<&str>) -> Option<Cluster> {
        match v.map(str::trim) {
            Some("devnet") => Some(Cluster::Devnet),
            Some("mainnet") => Some(Cluster::Mainnet),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Cluster::Devnet => "devnet",
            Cluster::Mainnet => "mainnet",
        }
    }
    /// The cluster's genesis hash: an RPC URL that answers with another cluster's is refused, so a devnet setting can
    /// never send to mainnet by a pasted URL.
    pub fn genesis_hash(self) -> &'static str {
        match self {
            Cluster::Devnet => "EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG",
            Cluster::Mainnet => "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Not seen (yet, or ever).
    Unknown,
    Confirmed,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxFound {
    pub block_time: Option<i64>,
    pub memos: Vec<String>,
}

pub trait Rpc {
    fn genesis_hash(&self) -> Result<String, String>;
    /// The latest blockhash and the last block height at which a transaction using it can land.
    fn latest_blockhash(&self) -> Result<([u8; 32], u64), String>;
    fn block_height(&self) -> Result<u64, String>;
    fn send(&self, tx: &[u8]) -> Result<String, String>;
    fn status(&self, signature: &str) -> Result<Status, String>;
    fn transaction(&self, signature: &str) -> Result<Option<TxFound>, String>;
}

pub struct HttpRpc {
    pub url: String,
}

impl HttpRpc {
    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let resp: Value = ureq::post(&self.url)
            .timeout(std::time::Duration::from_secs(20))
            .send_json(body)
            .map_err(|e| format!("{method}: {e}"))?
            .into_json()
            .map_err(|e| format!("{method}: {e}"))?;
        if let Some(err) = resp.get("error") {
            return Err(format!("{method}: {err}"));
        }
        resp.get("result").cloned().ok_or_else(|| format!("{method}: no result"))
    }
}

/// The memo strings in a `getTransaction` answer (jsonParsed): the Memo program's instructions, parsed.
pub fn memos_in(tx: &Value) -> Vec<String> {
    let id = crate::tx::MEMO_PROGRAM_ID;
    tx.pointer("/transaction/message/instructions")
        .and_then(Value::as_array)
        .map(|ins| {
            ins.iter()
                .filter(|i| i.get("programId").and_then(Value::as_str) == Some(id))
                .filter_map(|i| i.get("parsed").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

impl Rpc for HttpRpc {
    fn genesis_hash(&self) -> Result<String, String> {
        self.call("getGenesisHash", json!([]))?.as_str().map(str::to_string).ok_or_else(|| "getGenesisHash: not a string".into())
    }
    fn latest_blockhash(&self) -> Result<([u8; 32], u64), String> {
        let r = self.call("getLatestBlockhash", json!([{ "commitment": "confirmed" }]))?;
        let hash = r.pointer("/value/blockhash").and_then(Value::as_str).ok_or("getLatestBlockhash: no blockhash")?;
        let height = r.pointer("/value/lastValidBlockHeight").and_then(Value::as_u64).ok_or("getLatestBlockhash: no height")?;
        let bytes: [u8; 32] = bs58::decode(hash).into_vec().map_err(|e| e.to_string())?.try_into().map_err(|_| "blockhash is not 32 bytes")?;
        Ok((bytes, height))
    }
    fn block_height(&self) -> Result<u64, String> {
        self.call("getBlockHeight", json!([{ "commitment": "confirmed" }]))?.as_u64().ok_or_else(|| "getBlockHeight: not a number".into())
    }
    fn send(&self, tx: &[u8]) -> Result<String, String> {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(tx);
        let r = self.call("sendTransaction", json!([b64, { "encoding": "base64", "preflightCommitment": "confirmed" }]))?;
        r.as_str().map(str::to_string).ok_or_else(|| "sendTransaction: no signature".into())
    }
    fn status(&self, signature: &str) -> Result<Status, String> {
        let r = self.call("getSignatureStatuses", json!([[signature], { "searchTransactionHistory": true }]))?;
        let s = r.pointer("/value/0").cloned().unwrap_or(Value::Null);
        if s.is_null() {
            return Ok(Status::Unknown);
        }
        if let Some(err) = s.get("err").filter(|e| !e.is_null()) {
            return Ok(Status::Failed(err.to_string()));
        }
        Ok(match s.get("confirmationStatus").and_then(Value::as_str) {
            Some("confirmed") | Some("finalized") => Status::Confirmed,
            _ => Status::Unknown,
        })
    }
    fn transaction(&self, signature: &str) -> Result<Option<TxFound>, String> {
        let r = self.call("getTransaction", json!([signature, { "encoding": "jsonParsed", "commitment": "confirmed", "maxSupportedTransactionVersion": 0 }]))?;
        if r.is_null() {
            return Ok(None);
        }
        Ok(Some(TxFound { block_time: r.get("blockTime").and_then(Value::as_i64), memos: memos_in(&r) }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_devnet_or_mainnet() {
        assert_eq!(Cluster::from_env_value(None), None);
        assert_eq!(Cluster::from_env_value(Some("")), None);
        assert_eq!(Cluster::from_env_value(Some("on")), None);
        assert_eq!(Cluster::from_env_value(Some("devnet")), Some(Cluster::Devnet));
        assert_eq!(Cluster::from_env_value(Some(" mainnet ")), Some(Cluster::Mainnet));
    }

    #[test]
    fn reads_the_memo_out_of_a_parsed_transaction() {
        let tx = json!({ "blockTime": 1, "transaction": { "message": { "instructions": [
            { "programId": "11111111111111111111111111111111", "parsed": { "type": "transfer" } },
            { "programId": crate::tx::MEMO_PROGRAM_ID, "parsed": "OWB receipt v1|pub=totd|seq=1|root=ab|prev=-" },
        ] } } });
        assert_eq!(memos_in(&tx), vec!["OWB receipt v1|pub=totd|seq=1|root=ab|prev=-".to_string()]);
        assert!(memos_in(&json!({})).is_empty());
    }
}
