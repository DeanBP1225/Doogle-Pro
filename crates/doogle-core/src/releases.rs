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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupRelease {
    pub tag: String,
    pub version: String,
    pub notes: String,
    pub html_url: String,
    pub asset_name: String,
    pub asset_size: u64,
    pub download_url: String,
    pub checksum_name: Option<String>,
    pub checksum_url: Option<String>,
}

pub fn github_latest_api(repo: &str) -> Result<String, String> {
    let repo = repo.trim().trim_matches('/');
    let mut parts = repo.split('/');
    let owner = parts.next().unwrap_or("");
    let name = parts.next().unwrap_or("");
    if owner.is_empty() || name.is_empty() || parts.next().is_some() {
        return Err("GitHub repository must look like owner/name".into());
    }
    let ok = |text: &str| {
        !text.is_empty()
            && text
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.')
    };
    if !ok(owner) || !ok(name) {
        return Err("GitHub repository has unsupported characters".into());
    }
    Ok(format!(
        "https://api.github.com/repos/{owner}/{name}/releases/latest"
    ))
}

pub fn github_releases_api(repo: &str) -> Result<String, String> {
    let latest = github_latest_api(repo)?;
    Ok(format!(
        "{}?per_page=20",
        latest.trim_end_matches("/latest")
    ))
}

/// Pick a setup asset from one release object or from a releases array.
/// Pre-releases are included. A stable build prefers a newer stable release,
/// then a newer pre-release when that is the only update. A pre-release build
/// follows the highest SemVer, so `1.0.3` replaces `1.0.3-rc1`.
pub fn select_best_setup_release(body: &str, current: &str) -> Result<SetupRelease, String> {
    let value: Value = serde_json::from_str(body).map_err(|err| format!("release JSON is invalid: {err}"))?;
    if value.is_object() {
        return parse_setup_release(body);
    }
    let releases = value
        .as_array()
        .ok_or_else(|| "release feed is not a list".to_string())?;
    let mut parsed = Vec::new();
    for release in releases {
        if release.get("draft").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        let text = serde_json::to_string(release).unwrap_or_default();
        if let Ok(setup) = parse_setup_release(&text) {
            let flagged = release.get("prerelease").and_then(Value::as_bool).unwrap_or(false);
            parsed.push((setup, flagged || crate::version::is_prerelease(&parsed_version_of(release))));
        }
    }
    if parsed.is_empty() {
        return Err("release feed has no Doogle Pro installer asset".into());
    }
    let newer: Vec<_> = parsed
        .iter()
        .filter(|(release, _)| crate::version::is_newer(&release.version, current))
        .cloned()
        .collect();
    let current_pre = crate::version::is_prerelease(current);
    let only_prereleases = !newer.is_empty() && newer.iter().all(|(_, pre)| *pre);
    let pool = if newer.is_empty() { parsed } else { newer };
    let chosen = if current_pre || only_prereleases {
        pool.into_iter()
            .max_by(|a, b| crate::version::cmp_versions(&a.0.version, &b.0.version))
    } else {
        let stable = pool
            .iter()
            .filter(|(_, pre)| !pre)
            .max_by(|a, b| crate::version::cmp_versions(&a.0.version, &b.0.version))
            .cloned();
        stable.or_else(|| {
            pool.into_iter()
                .max_by(|a, b| crate::version::cmp_versions(&a.0.version, &b.0.version))
        })
    };
    chosen
        .map(|(release, _)| release)
        .ok_or_else(|| "release feed was empty".into())
}

fn parsed_version_of(release: &Value) -> String {
    release
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_start_matches('v')
        .to_string()
}

pub fn parse_setup_release(body: &str) -> Result<SetupRelease, String> {
    let value: Value = serde_json::from_str(body).map_err(|err| format!("release JSON is invalid: {err}"))?;
    let tag = value
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let version = tag.trim_start_matches('v').to_string();
    if version.is_empty() {
        return Err("release has no tag_name".into());
    }
    let assets = value
        .get("assets")
        .and_then(Value::as_array)
        .ok_or_else(|| "release has no assets".to_string())?;
    let setup = assets
        .iter()
        .filter(|asset| is_setup_package(asset.get("name").and_then(Value::as_str).unwrap_or("")))
        .max_by_key(|asset| setup_rank(asset.get("name").and_then(Value::as_str).unwrap_or("")))
        .ok_or_else(|| "release has no Doogle Pro installer asset".to_string())?;
    let checksum = assets.iter().find(|asset| {
        is_checksum_asset(asset.get("name").and_then(Value::as_str).unwrap_or(""))
    });
    Ok(SetupRelease {
        tag,
        version,
        notes: value.get("body").and_then(Value::as_str).unwrap_or("").to_string(),
        html_url: value.get("html_url").and_then(Value::as_str).unwrap_or("").to_string(),
        asset_name: setup.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
        asset_size: setup.get("size").and_then(Value::as_u64).unwrap_or(0),
        download_url: setup
            .get("browser_download_url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        checksum_name: checksum
            .and_then(|asset| asset.get("name"))
            .and_then(Value::as_str)
            .map(str::to_string),
        checksum_url: checksum
            .and_then(|asset| asset.get("browser_download_url"))
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

fn is_setup_package(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let archive = name.ends_with(".zip") || name.ends_with(".exe");
    if !archive {
        return false;
    }
    let installer = name.contains("dooglepro-installer") || name.contains("doogleprosetup");
    installer && (name.contains("windows") || name.ends_with(".exe"))
}

fn setup_rank(name: &str) -> u8 {
    let name = name.to_ascii_lowercase();
    if name.contains("dooglepro-installer") && name.contains("windows-x64") && name.ends_with(".zip") {
        4
    } else if name.contains("windows-x64") && name.ends_with(".zip") {
        3
    } else if name.ends_with(".zip") {
        2
    } else {
        1
    }
}

fn is_checksum_asset(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == "sha256sums.txt" || name.ends_with(".sha256") || name == "sha256sums"
}

pub fn sha256_from_sums(text: &str, file_name: &str) -> Option<String> {
    let wanted = file_name.replace('\\', "/");
    let wanted_name = wanted.rsplit('/').next().unwrap_or(&wanted);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let hash = parts.next().unwrap_or("");
        let name = parts.next().unwrap_or("").trim_start_matches('*');
        let name = name.rsplit('/').next().unwrap_or(name);
        if name.eq_ignore_ascii_case(wanted_name) && hash.len() >= 64 {
            return Some(hash[..64].to_ascii_lowercase());
        }
    }
    None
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
    fn github_release_picks_the_setup_zip_and_checksum() {
        let json = r#"{
          "tag_name": "v1.2.0",
          "body": "Daily driver fixes",
          "html_url": "https://github.com/dean-8gr2w/doogle-browser/releases/tag/v1.2.0",
          "assets": [
            {"name": "DooglePro-1.2.0-windows-x64.zip", "size": 10, "browser_download_url": "https://example.invalid/portable.zip"},
            {"name": "DoogleProSetup-1.2.0-windows-x64.exe", "size": 30, "browser_download_url": "https://example.invalid/setup.exe"},
            {"name": "DoogleProSetup-1.2.0-windows-x64.zip", "size": 20, "browser_download_url": "https://example.invalid/setup.zip"},
            {"name": "SHA256SUMS.txt", "size": 90, "browser_download_url": "https://example.invalid/SHA256SUMS.txt"}
          ]
        }"#;
        let release = parse_setup_release(json).unwrap();
        assert_eq!(release.version, "1.2.0");
        assert_eq!(release.asset_name, "DoogleProSetup-1.2.0-windows-x64.zip");
        let labelled = r#"{
          "tag_name": "v1.0.2",
          "assets": [
            {"name": "DooglePro-Portable-1.0.2-windows-x64.zip", "size": 10, "browser_download_url": "https://example.invalid/portable.zip"},
            {"name": "DoogleProSetup-1.0.2-windows-x64.zip", "size": 20, "browser_download_url": "https://example.invalid/legacy.zip"},
            {"name": "DooglePro-Installer-1.0.2-windows-x64.zip", "size": 30, "browser_download_url": "https://example.invalid/installer.zip"},
            {"name": "SHA256SUMS.txt", "size": 90, "browser_download_url": "https://example.invalid/SHA256SUMS.txt"}
          ]
        }"#;
        let preferred = parse_setup_release(labelled).unwrap();
        assert_eq!(preferred.asset_name, "DooglePro-Installer-1.0.2-windows-x64.zip");
        assert_eq!(preferred.download_url, "https://example.invalid/installer.zip");
        let legacy_only = r#"{
          "tag_name": "v1.0.1",
          "assets": [
            {"name": "DooglePro-1.0.1-windows-x64.zip", "size": 10, "browser_download_url": "https://example.invalid/old-portable.zip"},
            {"name": "DoogleProSetup-1.0.1-windows-x64.zip", "size": 20, "browser_download_url": "https://example.invalid/old-setup.zip"}
          ]
        }"#;
        assert_eq!(
            parse_setup_release(legacy_only).unwrap().asset_name,
            "DoogleProSetup-1.0.1-windows-x64.zip"
        );
        assert_eq!(release.asset_size, 20);
        assert_eq!(release.checksum_name.as_deref(), Some("SHA256SUMS.txt"));
        assert!(crate::version::is_newer(&release.version, "1.0.0"));
        assert!(!crate::version::is_newer("1.0.0", &release.version));
        let sums = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  DooglePro-1.2.0-windows-x64.zip\nbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb *DoogleProSetup-1.2.0-windows-x64.zip\n";
        assert_eq!(
            sha256_from_sums(sums, &release.asset_name).as_deref(),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );
        assert!(github_latest_api("dean-8gr2w/doogle-browser")
            .unwrap()
            .ends_with("/repos/dean-8gr2w/doogle-browser/releases/latest"));
        assert!(github_latest_api("not a repo").is_err());
        let feed = r#"[
          {"tag_name":"v1.0.2","prerelease":false,"assets":[{"name":"DooglePro-Installer-1.0.2-windows-x64.zip","size":2,"browser_download_url":"https://example.invalid/stable.zip"}]},
          {"tag_name":"v1.0.3-rc1","prerelease":true,"assets":[{"name":"DooglePro-Installer-1.0.3-rc1-windows-x64.zip","size":3,"browser_download_url":"https://example.invalid/rc.zip"}]},
          {"tag_name":"v1.0.3","prerelease":false,"assets":[{"name":"DooglePro-Installer-1.0.3-windows-x64.zip","size":4,"browser_download_url":"https://example.invalid/final.zip"}]}
        ]"#;
        assert_eq!(select_best_setup_release(feed, "1.0.2").unwrap().version, "1.0.3");
        assert_eq!(select_best_setup_release(feed, "1.0.3-rc1").unwrap().version, "1.0.3");
        let rc_only = r#"[{"tag_name":"v1.0.3-rc1","prerelease":true,"assets":[{"name":"DooglePro-Installer-1.0.3-rc1-windows-x64.zip","size":3,"browser_download_url":"https://example.invalid/rc.zip"}]}]"#;
        assert_eq!(select_best_setup_release(rc_only, "1.0.2").unwrap().version, "1.0.3-rc1");
        assert!(github_releases_api("DeanBP1225/Doogle-Pro").unwrap().contains("/releases?per_page=20"));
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
