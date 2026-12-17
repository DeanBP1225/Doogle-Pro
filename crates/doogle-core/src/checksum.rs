//! SHA-256 checks for engine packages, extension zips, and app updates.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex_encode(&hasher.finalize())
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|err| err.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buf).map_err(|err| err.to_string())?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hex_encode(&hasher.finalize()))
}

pub fn verify_sha256(actual_hex: &str, expected: &str) -> Result<(), String> {
    let actual = normalize_sha256(actual_hex)?;
    let expected = normalize_sha256(expected)?;
    if actual != expected {
        return Err(format!(
            "SHA-256 mismatch: expected {expected}, got {actual}"
        ));
    }
    Ok(())
}

pub fn verify_file(path: &Path, expected: &str) -> Result<String, String> {
    let actual = sha256_file(path)?;
    verify_sha256(&actual, expected)?;
    Ok(actual)
}

/// Accepts a bare hex digest, a `sha256:` prefix (GitHub asset digests), or a
/// `digest  filename` line.
pub fn normalize_sha256(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    let without_prefix = trimmed
        .strip_prefix("sha256:")
        .or_else(|| trimmed.strip_prefix("SHA256:"))
        .unwrap_or(trimmed);
    let hex = without_prefix
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if hex.len() != 64 || !hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return Err(format!("not a SHA-256 digest: {value}"));
    }
    Ok(hex)
}

pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_and_normalizes_github_digests() {
        let digest = sha256_hex(b"doogle");
        assert_eq!(digest.len(), 64);
        assert_eq!(normalize_sha256(&digest).unwrap(), digest);
        assert_eq!(
            normalize_sha256(&format!("sha256:{digest}")).unwrap(),
            digest
        );
        assert_eq!(
            normalize_sha256(&format!("{digest}  chrome.zip")).unwrap(),
            digest
        );
        assert!(normalize_sha256("abc").is_err());
        assert!(verify_sha256(&digest, &format!("SHA256:{digest}")).is_ok());
        assert!(verify_sha256(&digest, &sha256_hex(b"other")).is_err());
    }

    #[test]
    fn file_hash_rejects_a_mismatch() {
        let dir = crate::util::test_dir("checksum");
        let path = dir.join("blob.bin");
        std::fs::write(&path, b"abc").unwrap();
        let good = sha256_file(&path).unwrap();
        assert!(verify_file(&path, &good).is_ok());
        assert!(verify_file(&path, &sha256_hex(b"nope")).is_err());
    }
}
