//! Chromium extension ids. Unpacked and external extensions use the first 16
//! bytes of SHA-256, written in the `a`–`p` alphabet. On Windows the hashed
//! bytes are the path's UTF-16LE code units, with the drive letter uppercased.

use sha2::{Digest, Sha256};

pub fn chromium_id_for_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut id = String::with_capacity(32);
    for byte in digest.iter().take(16) {
        id.push(nibble_to_id(byte >> 4));
        id.push(nibble_to_id(byte & 0x0f));
    }
    id
}

fn nibble_to_id(nibble: u8) -> char {
    char::from(b'a' + nibble)
}

pub fn chromium_id_for_path(path: &str, windows: bool) -> String {
    if windows {
        let normalized = normalize_windows_path(path);
        let mut bytes = Vec::with_capacity(normalized.len() * 2);
        for unit in normalized.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        chromium_id_for_bytes(&bytes)
    } else {
        chromium_id_for_path_utf8(path)
    }
}

pub fn chromium_id_for_path_utf8(path: &str) -> String {
    chromium_id_for_bytes(path.as_bytes())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalExtension {
    pub id: String,
    pub path: String,
    pub version: String,
}

pub fn external_extension(path: &str, version: &str, windows: bool) -> ExternalExtension {
    let normalized = if windows {
        normalize_windows_path(path)
    } else {
        path.to_string()
    };
    ExternalExtension {
        id: chromium_id_for_path(&normalized, windows),
        path: normalized,
        version: version.to_string(),
    }
}

pub fn registry_add_commands(entry: &ExternalExtension) -> Vec<Vec<String>> {
    let key = format!(r"HKCU\Software\Chromium\Extensions\{}", entry.id);
    vec![
        vec![
            "reg".into(),
            "add".into(),
            key.clone(),
            "/v".into(),
            "path".into(),
            "/t".into(),
            "REG_SZ".into(),
            "/d".into(),
            entry.path.clone(),
            "/f".into(),
        ],
        vec![
            "reg".into(),
            "add".into(),
            key,
            "/v".into(),
            "version".into(),
            "/t".into(),
            "REG_SZ".into(),
            "/d".into(),
            entry.version.clone(),
            "/f".into(),
        ],
    ]
}

pub fn normalize_windows_path(path: &str) -> String {
    let mut text = path.replace('/', "\\");
    while text.ends_with('\\') && text.len() > 3 {
        text.pop();
    }
    let drive = text.as_bytes().first().copied();
    let colon = text.as_bytes().get(1).copied();
    if matches!((drive, colon), (Some(letter), Some(b':')) if letter.is_ascii_lowercase()) {
        let upper = (drive.unwrap() as char).to_ascii_uppercase().to_string();
        text.replace_range(..1, &upper);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_chromium_id_alphabet_for_a_known_hash() {
        assert_eq!(
            chromium_id_for_bytes(b"test"),
            "jpignaibiiemhngfjkcpokkamffknabf"
        );
        let id = chromium_id_for_path(r"c:\DooglePro\themes\bob-hud-dark\", true);
        assert_eq!(id.len(), 32);
        assert!(id.chars().all(|ch| ('a'..='p').contains(&ch)));
        assert_eq!(
            id,
            chromium_id_for_path(r"C:\DooglePro\themes\bob-hud-dark", true)
        );
        let entry = external_extension(r"C:\DooglePro\themes\bob-hud-dark", "1.0.0", true);
        let commands = registry_add_commands(&entry);
        assert_eq!(commands.len(), 2);
        assert!(commands[0].iter().any(|part| part == "REG_SZ"));
        assert!(commands[0]
            .iter()
            .any(|part| part.contains(r"HKCU\Software\Chromium\Extensions\")));
        assert!(!commands[0].iter().any(|part| part.contains("Google")));
    }
}
