//! THE PAYER KEY: a Solana CLI keypair file (a JSON array of 64 numbers: the 32-byte secret, then the 32-byte public
//! key), read from the path in OWB_RECEIPTS_KEYPAIR. It never lives in the repository, and no test reads one: tests
//! make a throwaway key in memory. On Unix the file must be readable by its own user only.

use ed25519_dalek::SigningKey;
use std::path::Path;

pub fn parse(json: &str) -> Result<SigningKey, String> {
    let bytes: Vec<u8> = serde_json::from_str(json).map_err(|_| "the keypair file is not a JSON array of 64 bytes".to_string())?;
    if bytes.len() != 64 {
        return Err(format!("the keypair holds {} bytes, not 64", bytes.len()));
    }
    let secret: [u8; 32] = bytes[..32].try_into().unwrap();
    let key = SigningKey::from_bytes(&secret);
    if key.verifying_key().to_bytes()[..] != bytes[32..] {
        return Err("the keypair's public half does not match its secret".into());
    }
    Ok(key)
}

pub fn load(path: &Path) -> Result<SigningKey, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.permissions().mode();
        if mode & 0o077 != 0 {
            return Err(format!("{} is readable by others (mode {:o}); chmod 600 it", path.display(), mode & 0o777));
        }
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text)
}

pub fn address(key: &SigningKey) -> String {
    bs58::encode(key.verifying_key().to_bytes()).into_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn throwaway_json() -> (SigningKey, String) {
        let mut seed = [0u8; 32];
        getrandom::getrandom(&mut seed).unwrap();
        let key = SigningKey::from_bytes(&seed);
        let mut all = seed.to_vec();
        all.extend_from_slice(&key.verifying_key().to_bytes());
        (key, serde_json::to_string(&all).unwrap())
    }

    #[test]
    fn reads_a_cli_keypair_made_in_memory() {
        let (key, json) = throwaway_json();
        assert_eq!(parse(&json).unwrap().to_bytes(), key.to_bytes());
        assert_eq!(bs58::decode(address(&key)).into_vec().unwrap().len(), 32);
    }

    #[test]
    fn refuses_a_short_a_mismatched_or_a_non_array_file() {
        assert!(parse("[1,2,3]").is_err());
        assert!(parse("\"secret\"").is_err());
        let (_, json) = throwaway_json();
        let mut v: Vec<u8> = serde_json::from_str(&json).unwrap();
        v[40] ^= 1;
        assert!(parse(&serde_json::to_string(&v).unwrap()).unwrap_err().contains("does not match"));
    }
}
