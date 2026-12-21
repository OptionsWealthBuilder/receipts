//! ONE MEMO TRANSACTION, built by hand in Solana's legacy wire format (no SDK): one signer (the payer), one
//! instruction to the Memo program with the payer as its only account, so the memo is signed by the key that paid.
//!
//! Layout: shortvec(1) ‖ signature(64) ‖ message, where message =
//! header [1 signer, 0 read-only signed, 1 read-only unsigned] ‖ shortvec(2) ‖ payer ‖ memo program ‖ blockhash(32) ‖
//! shortvec(1) ‖ [program index 1, shortvec(1) [0], shortvec(len) memo bytes].

use ed25519_dalek::{Signer, SigningKey};

/// The SPL Memo program (v2), the same address on every cluster.
pub const MEMO_PROGRAM_ID: &str = "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr";

/// Solana's compact-u16: seven bits at a time, low first, high bit = more.
pub fn shortvec(mut n: usize, out: &mut Vec<u8>) {
    loop {
        let mut b = (n & 0x7f) as u8;
        n >>= 7;
        if n != 0 {
            b |= 0x80;
        }
        out.push(b);
        if n == 0 {
            break;
        }
    }
}

pub fn memo_program() -> [u8; 32] {
    let v = bs58::decode(MEMO_PROGRAM_ID).into_vec().expect("the memo program id is base58");
    v.try_into().expect("the memo program id is 32 bytes")
}

pub fn message(payer: &[u8; 32], blockhash: &[u8; 32], memo: &str) -> Vec<u8> {
    let mut m = vec![1u8, 0, 1];
    shortvec(2, &mut m);
    m.extend_from_slice(payer);
    m.extend_from_slice(&memo_program());
    m.extend_from_slice(blockhash);
    shortvec(1, &mut m);
    m.push(1);
    shortvec(1, &mut m);
    m.push(0);
    shortvec(memo.len(), &mut m);
    m.extend_from_slice(memo.as_bytes());
    m
}

/// The signed transaction's bytes and its signature (base58), which is also the transaction's id.
pub fn signed(key: &SigningKey, blockhash: &[u8; 32], memo: &str) -> (Vec<u8>, String) {
    let payer = key.verifying_key().to_bytes();
    let msg = message(&payer, blockhash, memo);
    let sig = key.sign(&msg).to_bytes();
    let mut tx = Vec::with_capacity(1 + 64 + msg.len());
    shortvec(1, &mut tx);
    tx.extend_from_slice(&sig);
    tx.extend_from_slice(&msg);
    (tx, bs58::encode(sig).into_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signature, Verifier};

    pub(crate) fn throwaway_key() -> SigningKey {
        let mut seed = [0u8; 32];
        getrandom::getrandom(&mut seed).unwrap();
        SigningKey::from_bytes(&seed)
    }

    #[test]
    fn shortvec_matches_solanas_encoding() {
        for (n, want) in [(0usize, vec![0u8]), (1, vec![1]), (0x7f, vec![0x7f]), (0x80, vec![0x80, 0x01]), (300, vec![0xac, 0x02]), (0x3fff, vec![0xff, 0x7f]), (0x4000, vec![0x80, 0x80, 0x01])] {
            let mut out = Vec::new();
            shortvec(n, &mut out);
            assert_eq!(out, want, "{n}");
        }
    }

    #[test]
    fn the_memo_program_id_decodes() {
        assert_eq!(memo_program().len(), 32);
    }

    #[test]
    fn the_message_is_laid_out_byte_for_byte() {
        let payer = [9u8; 32];
        let hash = [4u8; 32];
        let m = message(&payer, &hash, "hi");
        assert_eq!(&m[..4], &[1, 0, 1, 2]);
        assert_eq!(&m[4..36], &payer);
        assert_eq!(&m[36..68], &memo_program());
        assert_eq!(&m[68..100], &hash);
        assert_eq!(&m[100..], &[1, 1, 1, 0, 2, b'h', b'i']);
    }

    #[test]
    fn the_transaction_is_signed_by_the_payer_over_the_message() {
        let key = throwaway_key();
        let hash = [3u8; 32];
        let (tx, sig58) = signed(&key, &hash, "OWB receipt v1|pub=totd|seq=1|root=00|prev=-");
        assert_eq!(tx[0], 1);
        let sig = Signature::from_bytes(tx[1..65].try_into().unwrap());
        assert_eq!(bs58::encode(sig.to_bytes()).into_string(), sig58);
        key.verifying_key().verify(&tx[65..], &sig).unwrap();
        assert_eq!(&tx[65 + 4..65 + 36], &key.verifying_key().to_bytes());
    }
}
