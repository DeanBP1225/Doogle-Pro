//! GitHub release selection for Ungoogled Chromium and uBlock Origin, plus the
//! Doogle Pro beta manifest format.

use serde_json::Value;

use crate::checksum::normalize_sha256;

pub const ENGINE_RELEASE_API: &str =
    "https://api.github.com/repos/ungoogled-software/ungoogled-chromium-windows/releases/latest";
pub const UBLOCK_RELEASE_API: &str = "https://api.github.com/repos/gorhill/uBlock/releases/latest";
pub const WEBSTORE_RELEASE_API: &str =
    "https://api.github.com/repos/NeverDecaf/chromium-web-store/releases/latest";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteAsset {
    pub version: String,
    pub name: String,
    pub url: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppManifest {
    pub channel: String,
    pub version: String,
    pub notes: String,
    pub download_url: Option<String>,
    pub sha256: Option<String>,
}

pub fn select_engine_asset(release_json: &str) -> Result<RemoteAsset, String> {
    select_asset(
        release_json,
        is_windows_x64_engine_zip,
        "Ungoogled Chromium Windows x64 zip",
    )
}

pub fn select_webstore_asset(release_json: &str) -> Result<RemoteAsset, String> {
    select_asset(
        release_json,
        is_webstore_package,
        "Chromium Web Store helper",
    )
}

pub fn is_webstore_package(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    (name.ends_with(".crx") || name.ends_with(".zip"))
        && name.contains("chromium")
        && !name.contains("firefox")
}

pub fn crx_zip_payload(bytes: &[u8]) -> Result<&[u8], String> {
    if bytes.starts_with(b"PK") {
        return Ok(bytes);
    }
    if bytes.len() < 16 || &bytes[0..4] != b"Cr24" {
        return Err("not a crx package".into());
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let start = if version == 3 {
        let header = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        12 + header
    } else if version == 2 {
        let public_key = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        let signature = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        16 + public_key + signature
    } else {
        return Err(format!("unsupported crx version {version}"));
    };
    if start > bytes.len() {
        return Err("crx header is truncated".into());
    }
    Ok(&bytes[start..])
}

pub fn select_ublock_asset(release_json: &str) -> Result<RemoteAsset, String> {
    select_asset(
        release_json,
        is_ublock_chromium_zip,
        "uBlock Origin Chromium zip",
    )
}

pub fn is_windows_x64_engine_zip(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("ungoogled-chromium_")
        && name.ends_with("_windows_x64.zip")
        && !name.contains("installer")
}

pub fn is_ublock_chromium_zip(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("ublock0_") && name.ends_with(".chromium.zip")
}

fn select_asset(
    release_json: &str,
    pred: fn(&str) -> bool,
    label: &str,
) -> Result<RemoteAsset, String> {
    let value: Value = serde_json::from_str(release_json)
        .map_err(|err| format!("release JSON is invalid: {err}"))?;
    let version = value
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_start_matches('v')
        .to_string();
    if version.is_empty() {
        return Err("release has no tag_name".into());
    }
    let assets = value
        .get("assets")
        .and_then(Value::as_array)
        .ok_or_else(|| "release has no assets".to_string())?;
    let mut matches = Vec::new();
    for asset in assets {
        let name = asset.get("name").and_then(Value::as_str).unwrap_or("");
        if !pred(name) {
            continue;
        }
        let url = asset
            .get("browser_download_url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if url.is_empty() {
            return Err(format!("asset {name} has no download URL"));
        }
        let digest = asset.get("digest").and_then(Value::as_str).unwrap_or("");
        let sha256 = normalize_sha256(digest).map_err(|_| {
            format!("asset {name} has no SHA-256 digest; refusing an unverified download")
        })?;
        matches.push(RemoteAsset {
            version: version.clone(),
            name: name.to_string(),
            url: url.to_string(),
            sha256,
        });
    }
    match matches.len() {
        0 => Err(format!("no {label} in this release")),
        1 => Ok(matches.remove(0)),
        _ => Err(format!(
            "release lists more than one {label}; refusing to guess"
        )),
    }
}

pub fn parse_app_manifest(json: &str) -> Result<AppManifest, String> {
    let value: Value = serde_json::from_str(json)
        .map_err(|err| format!("app manifest is not valid JSON: {err}"))?;
    if !value.is_object() {
        return Err("app manifest must be a JSON object".into());
    }
    let version = value
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_start_matches('v')
        .to_string();
    if version.is_empty() {
        return Err("app manifest has no version".into());
    }
    let channel = value
        .get("channel")
        .and_then(Value::as_str)
        .unwrap_or("beta")
        .trim()
        .to_string();
    let notes = value
        .get("notes")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let windows = value.get("windows_x64");
    let download_url = windows
        .and_then(|entry| entry.get("url"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(str::to_string);
    let sha_raw = windows
        .and_then(|entry| entry.get("sha256"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if download_url.is_some() && sha_raw.is_none() {
        return Err("app update URL requires a sha256".into());
    }
    let sha256 = match sha_raw {
        Some(value) => Some(normalize_sha256(value)?),
        None => None,
    };
    Ok(AppManifest {
        channel,
        version,
        notes,
        download_url,
        sha256,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine_fixture() -> String {
        r#"{
          "tag_name": "159.0.8154.58-1.1",
          "assets": [
            {
              "name": "ungoogled-chromium_159.0.8154.58-1.1_installer_x64.exe",
              "browser_download_url": "https://example.invalid/installer.exe",
              "digest": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            },
            {
              "name": "ungoogled-chromium_159.0.8154.58-1.1_windows_x64.zip",
              "browser_download_url": "https://example.invalid/ungoogled.zip",
              "digest": "sha256:2d0d7967644adf1c96c668bb998fef14ff631c7cfc6ccd9af451a7dd49326d83"
            },
            {
              "name": "ungoogled-chromium_159.0.8154.58-1.1_windows_arm64.zip",
              "browser_download_url": "https://example.invalid/arm.zip",
              "digest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
            }
          ]
        }"#
        .to_string()
    }

    #[test]
    fn selects_the_windows_x64_zip_and_requires_a_digest() {
        let asset = select_engine_asset(&engine_fixture()).unwrap();
        assert_eq!(asset.version, "159.0.8154.58-1.1");
        assert!(asset.name.ends_with("_windows_x64.zip"));
        assert!(!asset.name.contains("installer"));
        assert_eq!(
            asset.sha256,
            "2d0d7967644adf1c96c668bb998fef14ff631c7cfc6ccd9af451a7dd49326d83"
        );
        let mut value: Value = serde_json::from_str(&engine_fixture()).unwrap();
        value["assets"][1].as_object_mut().unwrap().remove("digest");
        let err = select_engine_asset(&value.to_string()).unwrap_err();
        assert!(err.contains("SHA-256"));
    }

    #[test]
    fn selects_the_ublock_chromium_zip_not_the_crx() {
        let json = r#"{
          "tag_name": "1.77.4",
          "assets": [
            {
              "name": "uBlock0_1.77.4.chromium.crx",
              "browser_download_url": "https://example.invalid/u.crx",
              "digest": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            },
            {
              "name": "uBlock0_1.77.4.chromium.zip",
              "browser_download_url": "https://example.invalid/u.zip",
              "digest": "sha256:fe5c6ed9c6edfaf0dce1cff875b2629f647be40b8ac571c1a5f8fece8d22e5c4"
            },
            {
              "name": "uBlock0_1.77.4.firefox.signed.xpi",
              "browser_download_url": "https://example.invalid/u.xpi",
              "digest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
            }
          ]
        }"#;
        let asset = select_ublock_asset(json).unwrap();
        assert_eq!(asset.version, "1.77.4");
        assert!(asset.name.ends_with(".chromium.zip"));
        assert!(ENGINE_RELEASE_API.contains("ungoogled-software/ungoogled-chromium-windows"));
        assert!(!ENGINE_RELEASE_API.contains("192.168."));
        assert!(UBLOCK_RELEASE_API.contains("gorhill/uBlock"));
    }

    #[test]
    fn app_manifest_requires_a_checksum_when_it_has_a_url() {
        let manifest = parse_app_manifest(
            r#"{
              "channel": "beta",
              "version": "1.0.1",
              "notes": "Fixes search fallback.",
              "windows_x64": {
                "url": "https://example.invalid/DooglePro-1.0.1-windows-x64.zip",
                "sha256": "abcabcabcabcabcabcabcabcabcabcabcabcabcabcabcabcabcabcabcabcabca"
              }
            }"#,
        )
        .unwrap();
        assert_eq!(manifest.channel, "beta");
        assert_eq!(manifest.version, "1.0.1");
        assert!(manifest.download_url.unwrap().contains("DooglePro"));
        assert!(manifest.sha256.unwrap().starts_with("abcabc"));
        let err = parse_app_manifest(
            r#"{"version":"1.0.2","windows_x64":{"url":"https://example.invalid/x.zip"}}"#,
        )
        .unwrap_err();
        assert!(err.contains("sha256"));
    }

    #[test]
    fn crx_payload_starts_at_the_zip() {
        let mut bytes = b"Cr24".to_vec();
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.extend_from_slice(&4u32.to_le_bytes());
        bytes.extend_from_slice(b"head");
        bytes.extend_from_slice(b"PK\x03\x04zip");
        assert_eq!(crx_zip_payload(&bytes).unwrap(), b"PK\x03\x04zip");
        let json = r#"{
          "tag_name": "1.0.0",
          "assets": [{
            "name": "Chromium.Web.Store.crx",
            "browser_download_url": "https://example.invalid/store.crx",
            "digest": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
          }]
        }"#;
        let asset = select_webstore_asset(json).unwrap();
        assert!(asset.name.ends_with(".crx"));
    }
}
