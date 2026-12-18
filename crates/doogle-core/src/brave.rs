//! Read-only Brave profile import. Bookmarks are copied into Doogle's profile.
//! Extensions are listed. Brave's directory is never written.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::bookmarks::{self, ImportStats, Roots};
use crate::util::write_json;

pub const LOCATION_COMPONENT: i64 = 5;
pub const LOCATION_EXTERNAL_COMPONENT: i64 = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BraveProfile {
    pub folder: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedExtension {
    pub id: String,
    pub name: String,
    pub version: String,
    pub enabled: bool,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionReport {
    pub listed: Vec<ListedExtension>,
    pub skipped_components: usize,
    pub unreadable: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BraveImportReport {
    pub profile_folder: String,
    pub profile_name: String,
    pub bookmarks: ImportStats,
    pub extensions: ExtensionReport,
}

pub fn chrome_user_data_dir(override_path: Option<&Path>) -> PathBuf {
    if let Some(path) = override_path {
        if !path.as_os_str().is_empty() {
            return path.to_path_buf();
        }
    }
    if let Some(value) = std::env::var_os("DOOGLE_PRO_CHROME_USER_DATA") {
        if !value.is_empty() {
            return PathBuf::from(value);
        }
    }
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Google")
        .join("Chrome")
        .join("User Data")
}

pub fn brave_user_data_dir(override_path: Option<&Path>) -> PathBuf {
    if let Some(path) = override_path {
        if !path.as_os_str().is_empty() {
            return path.to_path_buf();
        }
    }
    if let Some(value) = std::env::var_os("DOOGLE_PRO_BRAVE_USER_DATA") {
        if !value.is_empty() {
            return PathBuf::from(value);
        }
    }
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("BraveSoftware")
        .join("Brave-Browser")
        .join("User Data")
}

pub fn list_brave_profiles(root: &Path) -> Vec<BraveProfile> {
    let mut folders = Vec::new();
    if looks_like_profile(&root.join("Default")) {
        folders.push("Default".to_string());
    }
    if let Ok(entries) = fs::read_dir(root) {
        let mut numbered = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if profile_number(&name).is_some() && looks_like_profile(&entry.path()) {
                numbered.push(name);
            }
        }
        numbered.sort_by_key(|name| profile_number(name).unwrap_or(0));
        folders.extend(numbered);
    }
    folders
        .into_iter()
        .map(|folder| BraveProfile {
            name: profile_display_name(root, &folder),
            folder,
        })
        .collect()
}

fn profile_number(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("Profile ")?;
    if rest.is_empty() || !rest.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    rest.parse().ok()
}

fn looks_like_profile(dir: &Path) -> bool {
    dir.is_dir()
        && (dir.join("Preferences").is_file()
            || dir.join("Secure Preferences").is_file()
            || dir.join("Bookmarks").is_file()
            || dir.join("Extensions").is_dir())
}

fn profile_display_name(root: &Path, folder: &str) -> String {
    if let Some(name) = local_state_name(root, folder) {
        return name;
    }
    if let Ok(text) = read_to_string(&root.join(folder).join("Preferences")) {
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            if let Some(name) = value
                .pointer("/profile/name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
            {
                return name.to_string();
            }
        }
    }
    folder.to_string()
}

fn local_state_name(root: &Path, folder: &str) -> Option<String> {
    let text = read_to_string(&root.join("Local State")).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    value
        .pointer(&format!("/profile/info_cache/{folder}/name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
}

pub fn list_extensions(profile: &Path) -> ExtensionReport {
    let settings = load_extension_settings(profile);
    let extensions_dir = profile.join("Extensions");
    let mut listed = Vec::new();
    let mut skipped_components = 0;
    let mut unreadable = 0;
    let entries = match fs::read_dir(&extensions_dir) {
        Ok(entries) => entries,
        Err(_) => {
            return ExtensionReport {
                listed,
                skipped_components,
                unreadable,
            };
        }
    };
    for entry in entries.flatten() {
        let id = entry.file_name().to_string_lossy().to_string();
        if !entry.path().is_dir() {
            continue;
        }
        let location = settings
            .get(&id)
            .and_then(|value| value.get("location"))
            .and_then(Value::as_i64);
        if location == Some(LOCATION_COMPONENT) || location == Some(LOCATION_EXTERNAL_COMPONENT) {
            skipped_components += 1;
            continue;
        }
        match newest_version_dir(&entry.path()) {
            Some((version, manifest_path)) => match read_manifest(&manifest_path, &id) {
                Ok((name, description)) => {
                    let enabled = settings
                        .get(&id)
                        .and_then(|value| value.get("state"))
                        .and_then(Value::as_i64)
                        .map(|state| state == 1)
                        .unwrap_or(true);
                    listed.push(ListedExtension {
                        id,
                        name,
                        version,
                        enabled,
                        description,
                    });
                }
                Err(_) => unreadable += 1,
            },
            None => unreadable += 1,
        }
    }
    listed.sort_by(|left, right| left.name.cmp(&right.name));
    ExtensionReport {
        listed,
        skipped_components,
        unreadable,
    }
}

fn load_extension_settings(profile: &Path) -> serde_json::Map<String, Value> {
    let Ok(text) = read_to_string(&profile.join("Preferences")) else {
        return serde_json::Map::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return serde_json::Map::new();
    };
    value
        .pointer("/extensions/settings")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

fn newest_version_dir(extension_dir: &Path) -> Option<(String, PathBuf)> {
    let mut best: Option<(Vec<u64>, String, PathBuf)> = None;
    for entry in fs::read_dir(extension_dir).ok()?.flatten() {
        let version = entry.file_name().to_string_lossy().to_string();
        let manifest = entry.path().join("manifest.json");
        if !manifest.is_file() {
            continue;
        }
        let key = version_key(&version);
        let replace = match &best {
            None => true,
            Some((current, _, _)) => key > *current,
        };
        if replace {
            best = Some((key, version, manifest));
        }
    }
    best.map(|(_, version, manifest)| (version, manifest))
}

fn version_key(version: &str) -> Vec<u64> {
    version
        .split(|ch: char| !ch.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

fn read_manifest(path: &Path, fallback_id: &str) -> Result<(String, String), String> {
    let text = read_to_string(path)?;
    let value: Value = serde_json::from_str(&text).map_err(|err| err.to_string())?;
    let raw_name = value
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(fallback_id);
    let name = resolve_message(path.parent().unwrap_or(path), &value, raw_name);
    let raw_description = value
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("");
    let description = resolve_message(path.parent().unwrap_or(path), &value, raw_description);
    Ok((name, description))
}

fn resolve_message(extension_version_dir: &Path, manifest: &Value, raw: &str) -> String {
    let Some(key) = raw
        .strip_prefix("__MSG_")
        .and_then(|rest| rest.strip_suffix("__"))
    else {
        return raw.to_string();
    };
    let locale = manifest
        .get("default_locale")
        .and_then(Value::as_str)
        .unwrap_or("en");
    let messages = extension_version_dir
        .join("_locales")
        .join(locale)
        .join("messages.json");
    if let Ok(text) = read_to_string(&messages) {
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            if let Some(message) = value
                .get(key)
                .and_then(|entry| entry.get("message"))
                .and_then(Value::as_str)
            {
                return message.to_string();
            }
        }
    }
    raw.to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopiedExtension {
    pub id: String,
    pub name: String,
    pub version: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedExtension {
    pub id: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyReport {
    pub copied: Vec<CopiedExtension>,
    pub skipped: Vec<SkippedExtension>,
}

pub fn manifest_is_loadable(value: &Value) -> Result<(), String> {
    let version = value
        .get("manifest_version")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if version != 2 && version != 3 {
        return Err("manifest version is not 2 or 3".into());
    }
    if value
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .is_empty()
    {
        return Err("manifest has no name".into());
    }
    let theme_only = value.get("theme").is_some()
        && value.get("background").is_none()
        && value.get("content_scripts").is_none()
        && value.get("action").is_none()
        && value.get("browser_action").is_none();
    if theme_only {
        return Err("theme packs are not copied".into());
    }
    Ok(())
}

pub fn copy_user_extensions(profile: &Path, dest_root: &Path) -> CopyReport {
    copy_user_extensions_named(profile, dest_root, "brave")
}

pub fn copy_user_extensions_named(profile: &Path, dest_root: &Path, prefix: &str) -> CopyReport {
    let report = list_extensions(profile);
    let mut copied = Vec::new();
    let mut skipped = Vec::new();
    for _ in 0..report.skipped_components {
        skipped.push(SkippedExtension {
            id: "component".into(),
            reason: "Chromium component extension".into(),
        });
    }
    for listed in report.listed {
        let source = profile
            .join("Extensions")
            .join(&listed.id)
            .join(&listed.version);
        let manifest_path = source.join("manifest.json");
        let text = match read_to_string(&manifest_path) {
            Ok(text) => text,
            Err(err) => {
                skipped.push(SkippedExtension {
                    id: listed.id,
                    reason: err,
                });
                continue;
            }
        };
        let value: Value = match serde_json::from_str(&text) {
            Ok(value) => value,
            Err(err) => {
                skipped.push(SkippedExtension {
                    id: listed.id,
                    reason: err.to_string(),
                });
                continue;
            }
        };
        if let Err(err) = manifest_is_loadable(&value) {
            skipped.push(SkippedExtension {
                id: listed.id,
                reason: err,
            });
            continue;
        }
        let dest = dest_root.join(format!("{prefix}-{}", listed.id));
        if let Err(err) = copy_dir_readonly(&source, &dest) {
            skipped.push(SkippedExtension {
                id: listed.id,
                reason: err,
            });
            continue;
        }
        copied.push(CopiedExtension {
            id: listed.id,
            name: listed.name,
            version: listed.version,
            path: dest,
        });
    }
    CopyReport { copied, skipped }
}

fn copy_dir_readonly(source: &Path, dest: &Path) -> Result<(), String> {
    if dest.join("manifest.json").is_file() && source.join("manifest.json").is_file() {
        let existing = fs::read(dest.join("manifest.json")).ok();
        let incoming = fs::read(source.join("manifest.json")).ok();
        if existing.is_some() && existing == incoming {
            return Ok(());
        }
    }
    fs::create_dir_all(dest).map_err(|err| err.to_string())?;
    for entry in fs::read_dir(source).map_err(|err| err.to_string())? {
        let entry = entry.map_err(|err| err.to_string())?;
        let name = entry.file_name();
        let name_text = name.to_string_lossy();
        if name_text.contains("..") {
            continue;
        }
        let target = dest.join(&name);
        if entry.path().is_dir() {
            copy_dir_readonly(&entry.path(), &target)?;
        } else {
            let bytes = fs::read(entry.path()).map_err(|err| err.to_string())?;
            fs::write(&target, bytes).map_err(|err| err.to_string())?;
        }
    }
    Ok(())
}

pub fn import_brave(
    brave_root: &Path,
    profile_folder: Option<&str>,
    doogle_profile: &Path,
) -> Result<BraveImportReport, String> {
    let profiles = list_brave_profiles(brave_root);
    if profiles.is_empty() {
        return Err("no Brave profiles were found".into());
    }
    let chosen = match profile_folder {
        Some(folder) => profiles
            .into_iter()
            .find(|profile| profile.folder == folder)
            .ok_or_else(|| format!("Brave profile {folder} was not found"))?,
        None if profiles.len() == 1 => profiles.into_iter().next().unwrap(),
        None => {
            let names = profiles
                .iter()
                .map(|profile| format!("{} ({})", profile.name, profile.folder))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "Brave has more than one profile. Choose one: {names}"
            ));
        }
    };
    let profile_dir = brave_root.join(&chosen.folder);
    let extension_report = list_extensions(&profile_dir);
    let bookmark_text = read_to_string(&profile_dir.join("Bookmarks"))?;
    let imported = bookmarks::parse_bookmarks(&bookmark_text)?;
    let dest_path = doogle_profile.join("Bookmarks");
    let mut existing = if dest_path.is_file() {
        let text = read_to_string(&dest_path)?;
        bookmarks::parse_bookmarks(&text).unwrap_or_default()
    } else {
        Roots::default()
    };
    let stats = bookmarks::merge_roots(&mut existing, &imported);
    fs::create_dir_all(doogle_profile).map_err(|err| err.to_string())?;
    write_json(&dest_path, &bookmarks::to_chromium_json(&existing))?;
    Ok(BraveImportReport {
        profile_folder: chosen.folder,
        profile_name: chosen.name,
        bookmarks: stats,
        extensions: extension_report,
    })
}

fn read_to_string(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|err| format!("could not read {}: {err}", path.display()))?;
    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|err| format!("could not read {}: {err}", path.display()))?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checksum::{sha256_file, sha256_hex};

    fn write(path: &Path, body: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, body).unwrap();
    }

    fn snapshot(dir: &Path) -> Vec<(PathBuf, String)> {
        let mut out = Vec::new();
        fn walk(dir: &Path, root: &Path, out: &mut Vec<(PathBuf, String)>) {
            for entry in fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, root, out);
                } else {
                    out.push((
                        path.strip_prefix(root).unwrap().to_path_buf(),
                        sha256_file(&path).unwrap(),
                    ));
                }
            }
        }
        walk(dir, dir, &mut out);
        out.sort();
        out
    }

    #[test]
    fn import_is_read_only_and_lists_user_extensions() {
        let dir = crate::util::test_dir("brave");
        let brave = dir.join("Brave").join("User Data");
        let profile = brave.join("Default");
        write(
            &brave.join("Local State"),
            r#"{"profile":{"info_cache":{"Default":{"name":"Dean"}}}}"#,
        );
        write(
            &profile.join("Bookmarks"),
            r#"{
              "version": 1,
              "roots": {
                "bookmark_bar": {
                  "type": "folder",
                  "name": "Bookmarks bar",
                  "children": [
                    {
                      "type": "folder",
                      "name": "Work",
                      "children": [
                        {"type": "url", "name": "Specs", "url": "https://example.com/specs"}
                      ]
                    }
                  ]
                },
                "other": {"type": "folder", "name": "Other bookmarks", "children": []},
                "synced": {"type": "folder", "name": "Mobile bookmarks", "children": []}
              }
            }"#,
        );
        write(
            &profile.join("Preferences"),
            r#"{
              "extensions": {
                "settings": {
                  "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa": {"location": 1, "state": 1},
                  "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb": {"location": 5, "state": 1}
                }
              }
            }"#,
        );
        write(
            &profile
                .join("Extensions")
                .join("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
                .join("1.2.0")
                .join("manifest.json"),
            r#"{"name":"__MSG_extName__","description":"Blocks things","default_locale":"en","manifest_version":3}"#,
        );
        write(
            &profile
                .join("Extensions")
                .join("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
                .join("1.2.0")
                .join("_locales")
                .join("en")
                .join("messages.json"),
            r#"{"extName":{"message":"Example Shield"}}"#,
        );
        write(
            &profile
                .join("Extensions")
                .join("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
                .join("1.0.0")
                .join("manifest.json"),
            r#"{"name":"Old","manifest_version":3}"#,
        );
        write(
            &profile
                .join("Extensions")
                .join("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
                .join("1.0.0")
                .join("manifest.json"),
            r#"{"name":"Component","manifest_version":2}"#,
        );
        let before = snapshot(&brave);
        let doogle = dir.join("DoogleProfile");
        let report = import_brave(&brave, None, &doogle).unwrap();
        let after = snapshot(&brave);
        assert_eq!(before, after);
        assert_eq!(report.profile_name, "Dean");
        assert_eq!(report.bookmarks.added, 1);
        assert_eq!(report.extensions.skipped_components, 1);
        assert_eq!(report.extensions.listed.len(), 1);
        assert_eq!(report.extensions.listed[0].name, "Example Shield");
        assert_eq!(report.extensions.listed[0].version, "1.2.0");
        let copied = copy_user_extensions(&profile, &dir.join("ext"));
        assert_eq!(copied.copied.len(), 1);
        assert!(copied.copied[0]
            .path
            .ends_with("brave-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"));
        assert!(copied.copied[0].path.join("manifest.json").is_file());
        assert!(copied
            .skipped
            .iter()
            .any(|item| item.reason.contains("component")));
        assert_eq!(snapshot(&brave), before);
        let saved = fs::read_to_string(doogle.join("Bookmarks")).unwrap();
        assert!(saved.contains("Work"));
        assert!(saved.contains("https://example.com/specs"));
        let again = import_brave(&brave, Some("Default"), &doogle).unwrap();
        assert_eq!(again.bookmarks.added, 0);
        assert_eq!(again.bookmarks.skipped, 1);
        assert_ne!(sha256_hex(b"brave-was-modified"), before[0].1);
    }

    #[test]
    fn multiple_profiles_require_a_choice() {
        let dir = crate::util::test_dir("brave-multi");
        let brave = dir.join("User Data");
        write(
            &brave.join("Default").join("Bookmarks"),
            r#"{"version":1,"roots":{"bookmark_bar":{"type":"folder","children":[]},"other":{"type":"folder","children":[]},"synced":{"type":"folder","children":[]}}}"#,
        );
        write(
            &brave.join("Profile 1").join("Bookmarks"),
            r#"{"version":1,"roots":{"bookmark_bar":{"type":"folder","children":[]},"other":{"type":"folder","children":[]},"synced":{"type":"folder","children":[]}}}"#,
        );
        let err = import_brave(&brave, None, &dir.join("out")).unwrap_err();
        assert!(err.contains("Choose one"));
        let profiles = list_brave_profiles(&brave);
        assert_eq!(profiles.len(), 2);
    }
}
