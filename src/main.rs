//! owb-receipts — see README.md.
//!
//!   owb-receipts drain                         send what the pipeline queued (the timer's command)
//!   owb-receipts verify <call.txt> <receipt.json> [--offline]
//!   owb-receipts chain <publication>           check this box's filed receipts for gaps and broken links
//!   owb-receipts address                       print the payer's address (for the devnet airdrop in README)
//!
//! Environment: OWB_RECEIPTS=devnet|mainnet (anything else: off), OWB_RECEIPTS_RPC_URL, OWB_RECEIPTS_KEYPAIR
//! (default /etc/owb-data/solana-receipts.json), OWB_RECEIPTS_DIR (default /var/lib/owb-receipts).

use owb_receipts::chain::{check, Found};
use owb_receipts::drain::{drain, Dirs, Receipt};
use owb_receipts::memo::decode;
use owb_receipts::rpc::{Cluster, HttpRpc, Rpc};
use owb_receipts::verify::{utc, verify_call};
use owb_receipts::keypair;
use std::path::PathBuf;
use std::process::ExitCode;

/// This build sends to devnet only. Mainnet is a separate, deliberate change: remove this line and say so in review.
const MAINNET_ENABLED: bool = false;

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn cluster() -> Result<Option<Cluster>, String> {
    match Cluster::from_env_value(env("OWB_RECEIPTS").as_deref()) {
        Some(Cluster::Mainnet) if !MAINNET_ENABLED => Err("OWB_RECEIPTS=mainnet: this build sends to devnet only".into()),
        c => Ok(c),
    }
}

fn base_dir() -> PathBuf {
    PathBuf::from(env("OWB_RECEIPTS_DIR").unwrap_or_else(|| "/var/lib/owb-receipts".into()))
}

fn http() -> Result<HttpRpc, String> {
    Ok(HttpRpc { url: env("OWB_RECEIPTS_RPC_URL").ok_or("OWB_RECEIPTS_RPC_URL is not set")? })
}

fn key() -> Result<ed25519_dalek::SigningKey, String> {
    keypair::load(&PathBuf::from(env("OWB_RECEIPTS_KEYPAIR").unwrap_or_else(|| "/etc/owb-data/solana-receipts.json".into())))
}

fn run(args: &[String]) -> Result<bool, String> {
    match args.first().map(String::as_str) {
        Some("drain") => {
            let Some(c) = cluster()? else {
                println!("receipts are off (OWB_RECEIPTS is not devnet or mainnet); nothing sent");
                return Ok(true);
            };
            let rpc = http()?;
            let out = drain(&base_dir(), c, &key()?, &rpc, 20, &|| std::thread::sleep(std::time::Duration::from_millis(1500)))?;
            for line in &out.log {
                println!("{line}");
            }
            Ok(out.failures == 0)
        }
        Some("verify") => {
            let (Some(text_path), Some(receipt_path)) = (args.get(1), args.get(2)) else {
                return Err("usage: owb-receipts verify <call.txt> <receipt.json> [--offline]".into());
            };
            let offline = args.iter().any(|a| a == "--offline");
            let text = std::fs::read_to_string(text_path).map_err(|e| format!("{text_path}: {e}"))?;
            let r: Receipt = serde_json::from_str(&std::fs::read_to_string(receipt_path).map_err(|e| format!("{receipt_path}: {e}"))?)
                .map_err(|e| format!("{receipt_path}: {e}"))?;
            let client = if offline { None } else { Some(http()?) };
            let v = verify_call(&text, &r, client.as_ref().map(|c| c as &dyn Rpc))?;
            println!("in the receipt: call {} of {}, {} receipt #{} ({}), transaction {}", v.index + 1, v.of, r.publication, r.seq, r.cluster, r.signature);
            match v.block_time {
                Some(t) => println!("on chain by: {}", utc(t)),
                None if offline => println!("offline: the proof and the memo check; the transaction was not read"),
                None => println!("on chain; the cluster gave no block time"),
            }
            Ok(true)
        }
        Some("chain") => {
            let publication = args.get(1).ok_or("usage: owb-receipts chain <publication>")?;
            let c = cluster()?.unwrap_or(Cluster::Devnet);
            let dir = Dirs::new(&base_dir(), c).receipts.join(publication);
            let mut found = Vec::new();
            for e in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten() {
                let r: Receipt = serde_json::from_str(&std::fs::read_to_string(e.path()).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                let memo = decode(&r.memo).ok_or_else(|| format!("{}: not a v1 memo", e.path().display()))?;
                found.push(Found { memo, signature: r.signature });
            }
            let problems = check(publication, &found);
            println!("{publication}: {} receipt(s), {} problem(s)", found.len(), problems.len());
            for p in &problems {
                println!("  {p:?}");
            }
            Ok(problems.is_empty())
        }
        Some("address") => {
            println!("{}", keypair::address(&key()?));
            Ok(true)
        }
        _ => Err("usage: owb-receipts drain | verify <call.txt> <receipt.json> [--offline] | chain <publication> | address".into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("owb-receipts: {e}");
            ExitCode::FAILURE
        }
    }
}
