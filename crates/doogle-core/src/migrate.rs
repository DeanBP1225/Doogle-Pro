//! Read-only migration from browsers already on this PC.
//! Source profiles are only opened for reading. Doogle writes into its own
//! profile and extension folders.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

use crate::bookmarks::{self, ImportStats, Roots};
use crate::brave::{self, CopyReport};
use crate::util::write_json;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserFamily {
    Chromium,
    Gecko,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RootKind {
    LocalUserData,
    RoamingProfile,
    Firefox,
}

struct Spec {
    id: &'static str,
    name: &'static str,
    process: &'static str,
    family: BrowserFamily,
    kind: RootKind,
    relative: &'static [&'static str],
}

const CATALOG: &[Spec] = &[
    Spec { id: "brave", name: "Brave", process: "brave.exe", family: BrowserFamily::Chromium, kind: RootKind::LocalUserData, relative: &["BraveSoftware", "Brave-Browser", "User Data"] },
    Spec { id: "chrome", name: "Google Chrome", process: "chrome.exe", family: BrowserFamily::Chromium, kind: RootKind::LocalUserData, relative: &["Google", "Chrome", "User Data"] },
    Spec { id: "edge", name: "Microsoft Edge", process: "msedge.exe", family: BrowserFamily::Chromium, kind: RootKind::LocalUserData, relative: &["Microsoft", "Edge", "User Data"] },
    Spec { id: "vivaldi", name: "Vivaldi", process: "vivaldi.exe", family: BrowserFamily::Chromium, kind: RootKind::LocalUserData, relative: &["Vivaldi", "User Data"] },
    Spec { id: "opera", name: "Opera", process: "opera.exe", family: BrowserFamily::Chromium, kind: RootKind::RoamingProfile, relative: &["Opera Software", "Opera Stable"] },
    Spec { id: "operagx", name: "Opera GX", process: "opera.exe", family: BrowserFamily::Chromium, kind: RootKind::RoamingProfile, relative: &["Opera Software", "Opera GX Stable"] },
    Spec { id: "firefox", name: "Firefox", process: "firefox.exe", family: BrowserFamily::Gecko, kind: RootKind::Firefox, relative: &["Mozilla", "Firefox"] },
    Spec { id: "librewolf", name: "LibreWolf", process: "librewolf.exe", family: BrowserFamily::Gecko, kind: RootKind::Firefox, relative: &["librewolf"] },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedBrowser {
    pub id: String,
    pub name: String,
    pub process: String,
    pub family: BrowserFamily,
    pub root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MigrationReport {
    pub lines: Vec<String>,
    pub bookmarks_added: usize,
    pub extensions_copied: usize,
    pub settings_files: usize,
    pub locks_skipped: usize,
}

pub fn detect_installed(local_app_data: &Path, roaming_app_data: &Path) -> Vec<DetectedBrowser> {
    let mut found = Vec::new();
    for spec in CATALOG {
        let base = match spec.kind {
            RootKind::LocalUserData => local_app_data,
            RootKind::RoamingProfile | RootKind::Firefox => roaming_app_data,
        };
        let mut root = base.to_path_buf();
        for part in spec.relative {
            root.push(part);
        }
        if spec.id == "librewolf" && !looks_present(spec, &root) {
            root = roaming_app_data.join("LibreWolf");
        }
        if looks_present(spec, &root) {
            found.push(DetectedBrowser {
                id: spec.id.to_string(),
                name: spec.name.to_string(),
                process: spec.process.to_string(),
                family: spec.family,
                root,
            });
        }
    }
    found
}

fn looks_present(spec: &Spec, root: &Path) -> bool {
    match spec.kind {
        RootKind::LocalUserData => {
            root.join("Local State").is_file()
                || root.join("Default").is_dir()
                || root.join("Bookmarks").is_file()
        }
        RootKind::RoamingProfile => {
            root.join("Bookmarks").is_file() || root.join("Preferences").is_file()
        }
        RootKind::Firefox => root.join("profiles.ini").is_file() || firefox_profile_dir(root).is_some(),
    }
}

pub fn processes_to_close(selected_ids: &[String], running_images: &[String]) -> Vec<String> {
    let running: Vec<String> = running_images
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();
    let mut out = Vec::new();
    for id in selected_ids {
        let Some(spec) = CATALOG.iter().find(|spec| spec.id == id) else {
            continue;
        };
        let image = spec.process.to_ascii_lowercase();
        if running.iter().any(|name| name == &image) && !out.contains(&image) {
            out.push(image);
        }
    }
    if running.iter().any(|name| name == "dooglepro.exe") && !out.contains(&"dooglepro.exe".to_string()) {
        out.push("dooglepro.exe".into());
    }
    out
}

pub fn parse_tasklist_csv(text: &str) -> Vec<(String, u32)> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let fields = csv_fields(line.trim());
        if fields.len() < 2 {
            continue;
        }
        let name = fields[0].trim();
        if name.is_empty() || name.eq_ignore_ascii_case("Image Name") {
            continue;
        }
        if let Ok(pid) = fields[1].trim().parse::<u32>() {
            rows.push((name.to_string(), pid));
        }
    }
    rows
}

fn csv_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for ch in line.chars() {
        match ch {
            '"' => quoted = !quoted,
            ',' if !quoted => fields.push(std::mem::take(&mut current)),
            _ => current.push(ch),
        }
    }
    fields.push(current);
    fields
}

pub fn migrate_browsers(
    selected_ids: &[String],
    local_app_data: &Path,
    roaming_app_data: &Path,
    extensions_root: &Path,
    profile_dir: &Path,
) -> MigrationReport {
    let detected = detect_installed(local_app_data, roaming_app_data);
    let mut report = MigrationReport::default();
    for id in selected_ids {
        let Some(browser) = detected.iter().find(|browser| browser.id == id.as_str()) else {
            report.lines.push(format!("{id} was not found"));
            continue;
        };
        match browser.family {
            BrowserFamily::Chromium => import_chromium(browser, extensions_root, profile_dir, &mut report),
            BrowserFamily::Gecko => import_gecko(browser, profile_dir, &mut report),
        }
    }
    report
}

fn import_chromium(
    browser: &DetectedBrowser,
    extensions_root: &Path,
    profile_dir: &Path,
    report: &mut MigrationReport,
) {
    let profile = chromium_profile(&browser.root);
    if !profile.is_dir() {
        report.lines.push(format!("{} profile was not found", browser.name));
        return;
    }
    let bookmarks = profile.join("Bookmarks");
    if bookmarks.is_file() {
        match merge_chromium_bookmarks(&bookmarks, &profile_dir.join("Bookmarks")) {
            Ok(stats) => {
                report.bookmarks_added += stats.added;
                report.lines.push(format!(
                    "{} bookmarks: {} added, {} already kept",
                    browser.name, stats.added, stats.skipped
                ));
            }
            Err(err) => report.lines.push(format!("{} bookmarks: {err}", browser.name)),
        }
    }
    let copied: CopyReport = brave::copy_user_extensions_named(&profile, extensions_root, &browser.id);
    report.extensions_copied += copied.copied.len();
    let mut settings_files = 0;
    let mut locks = 0;
    for extension in &copied.copied {
        let copy = copy_extension_settings(&profile, &extension.id, profile_dir);
        settings_files += copy.files;
        locks += copy.locks_skipped;
    }
    report.settings_files += settings_files;
    report.locks_skipped += locks;
    report.lines.push(format!(
        "{} extensions: {} copied, {} setting files, {} lock files skipped",
        browser.name,
        copied.copied.len(),
        settings_files,
        locks
    ));
}

fn chromium_profile(root: &Path) -> PathBuf {
    let default = root.join("Default");
    if default.is_dir() {
        default
    } else {
        root.to_path_buf()
    }
}

fn merge_chromium_bookmarks(source: &Path, dest: &Path) -> Result<ImportStats, String> {
    let text = read_to_string(source)?;
    let imported = bookmarks::parse_bookmarks(&text)?;
    let mut existing = if dest.is_file() {
        bookmarks::parse_bookmarks(&read_to_string(dest)?).unwrap_or_default()
    } else {
        Roots::default()
    };
    let stats = bookmarks::merge_roots(&mut existing, &imported);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    write_json(dest, &bookmarks::to_chromium_json(&existing))?;
    Ok(stats)
}

#[derive(Debug, Default)]
pub struct SettingsCopy {
    pub files: usize,
    pub locks_skipped: usize,
}

pub fn copy_extension_settings(profile: &Path, extension_id: &str, dest_profile: &Path) -> SettingsCopy {
    if !safe_id(extension_id) {
        return SettingsCopy::default();
    }
    let mut copy = SettingsCopy::default();
    let pairs = [
        (
            profile.join("Local Extension Settings").join(extension_id),
            dest_profile.join("Local Extension Settings").join(extension_id),
        ),
        (
            profile.join("Sync Extension Settings").join(extension_id),
            dest_profile.join("Sync Extension Settings").join(extension_id),
        ),
        (
            profile.join("IndexedDB").join(format!("chrome-extension_{extension_id}_0.indexeddb.leveldb")),
            dest_profile.join("IndexedDB").join(format!("chrome-extension_{extension_id}_0.indexeddb.leveldb")),
        ),
    ];
    for (source, dest) in pairs {
        if source.is_dir() {
            let _ = copy_tree_skip_locks(&source, &dest, &mut copy);
        }
    }
    copy
}

fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|ch| ch.is_ascii_alphanumeric())
}

fn copy_tree_skip_locks(source: &Path, dest: &Path, copy: &mut SettingsCopy) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(|err| err.to_string())?;
    for entry in fs::read_dir(source).map_err(|err| err.to_string())? {
        let entry = entry.map_err(|err| err.to_string())?;
        let name = entry.file_name();
        let name_text = name.to_string_lossy();
        if name_text.eq_ignore_ascii_case("LOCK") {
            copy.locks_skipped += 1;
            continue;
        }
        let target = dest.join(&name);
        if entry.path().is_dir() {
            copy_tree_skip_locks(&entry.path(), &target, copy)?;
        } else {
            match fs::read(entry.path()) {
                Ok(bytes) => {
                    fs::write(&target, bytes).map_err(|err| err.to_string())?;
                    copy.files += 1;
                }
                Err(err) => {
                    let _ = err;
                }
            }
        }
    }
    Ok(())
}

fn import_gecko(browser: &DetectedBrowser, profile_dir: &Path, report: &mut MigrationReport) {
    let Some(profile) = firefox_profile_dir(&browser.root) else {
        report.lines.push(format!("{} profile was not found", browser.name));
        return;
    };
    let places = profile.join("places.sqlite");
    if !places.is_file() {
        report.lines.push(format!("{} has no places.sqlite", browser.name));
        return;
    }
    match firefox_bookmarks(&places) {
        Ok(imported) => {
            let dest = profile_dir.join("Bookmarks");
            let mut existing = if dest.is_file() {
                read_to_string(&dest)
                    .ok()
                    .and_then(|text| bookmarks::parse_bookmarks(&text).ok())
                    .unwrap_or_default()
            } else {
                Roots::default()
            };
            let stats = bookmarks::merge_roots(&mut existing, &imported);
            if let Some(parent) = dest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Err(err) = write_json(&dest, &bookmarks::to_chromium_json(&existing)) {
                report.lines.push(format!("{} bookmarks: {err}", browser.name));
                return;
            }
            report.bookmarks_added += stats.added;
            report.lines.push(format!(
                "{} bookmarks: {} added from places.sqlite",
                browser.name, stats.added
            ));
        }
        Err(err) => report.lines.push(format!("{} bookmarks: {err}", browser.name)),
    }
}

pub fn firefox_profile_dir(root: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(root.join("profiles.ini")).ok()?;
    let mut path = None;
    let mut relative = true;
    let mut is_default = false;
    let mut fallback = None;
    let mut chosen = None;
    let flush = |path: &mut Option<String>, relative: bool, is_default: bool, fallback: &mut Option<PathBuf>, chosen: &mut Option<PathBuf>| {
        let Some(path) = path.take() else { return };
        let full = if relative { root.join(&path) } else { PathBuf::from(&path) };
        if fallback.is_none() {
            *fallback = Some(full.clone());
        }
        if is_default {
            *chosen = Some(full);
        }
    };
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            flush(&mut path, relative, is_default, &mut fallback, &mut chosen);
            relative = true;
            is_default = false;
            continue;
        }
        if let Some(value) = line.strip_prefix("Path=") {
            path = Some(value.to_string());
        } else if line.eq_ignore_ascii_case("IsRelative=0") {
            relative = false;
        } else if line.eq_ignore_ascii_case("Default=1") {
            is_default = true;
        }
    }
    flush(&mut path, relative, is_default, &mut fallback, &mut chosen);
    chosen.or(fallback).filter(|dir| dir.join("places.sqlite").is_file() || dir.is_dir())
}

pub fn firefox_bookmarks(places: &Path) -> Result<Roots, String> {
    let temp_dir = std::env::temp_dir().join(format!("doogle-places-{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir).map_err(|err| err.to_string())?;
    let temp = temp_dir.join("places.sqlite");
    fs::copy(places, &temp).map_err(|err| format!("could not copy places.sqlite: {err}"))?;
    for suffix in ["-wal", "-shm"] {
        let side = PathBuf::from(format!("{}{suffix}", places.display()));
        if side.is_file() {
            let _ = fs::copy(&side, temp_dir.join(format!("places.sqlite{suffix}")));
        }
    }
    let result = read_places(&temp);
    let _ = fs::remove_dir_all(&temp_dir);
    result
}

fn read_places(path: &Path) -> Result<Roots, String> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|err| err.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT id, IFNULL(parent, 0), IFNULL(type, 0), IFNULL(title, ''), IFNULL((SELECT url FROM moz_places WHERE id = moz_bookmarks.fk), '') FROM moz_bookmarks",
        )
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok(PlaceRow {
                id: row.get(0)?,
                parent: row.get(1)?,
                kind: row.get(2)?,
                title: row.get(3)?,
                url: row.get(4)?,
            })
        })
        .map_err(|err| err.to_string())?;
    let mut records = Vec::new();
    for row in rows {
        records.push(row.map_err(|err| err.to_string())?);
    }
    Ok(places_to_roots(&records))
}

struct PlaceRow {
    id: i64,
    parent: i64,
    kind: i64,
    title: String,
    url: String,
}

fn places_to_roots(rows: &[PlaceRow]) -> Roots {
    let folder_id = |name: &str| -> Option<i64> {
        rows.iter()
            .find(|row| row.kind == 2 && row.title.eq_ignore_ascii_case(name))
            .map(|row| row.id)
    };
    let mut roots = Roots::default();
    if let Some(id) = folder_id("toolbar") {
        roots.bar = place_children(rows, id);
    }
    if let Some(id) = folder_id("mobile") {
        roots.mobile = place_children(rows, id);
    }
    if let Some(id) = folder_id("unfiled") {
        roots.other = place_children(rows, id);
    }
    if let Some(id) = folder_id("menu") {
        roots.other.extend(place_children(rows, id));
    }
    if roots.bar.is_empty() && roots.other.is_empty() && roots.mobile.is_empty() {
        roots.other = rows
            .iter()
            .filter(|row| row.kind == 1 && is_web_url(&row.url))
            .map(|row| bookmarks::Node {
                name: if row.title.is_empty() { row.url.clone() } else { row.title.clone() },
                url: Some(row.url.clone()),
                children: Vec::new(),
            })
            .collect();
    }
    roots
}

fn place_children(rows: &[PlaceRow], parent: i64) -> Vec<bookmarks::Node> {
    let mut nodes = Vec::new();
    for row in rows.iter().filter(|row| row.parent == parent) {
        if row.kind == 2 {
            let children = place_children(rows, row.id);
            if !children.is_empty() {
                nodes.push(bookmarks::Node {
                    name: row.title.clone(),
                    url: None,
                    children,
                });
            }
        } else if row.kind == 1 && is_web_url(&row.url) {
            nodes.push(bookmarks::Node {
                name: if row.title.is_empty() { row.url.clone() } else { row.title.clone() },
                url: Some(row.url.clone()),
                children: Vec::new(),
            });
        }
    }
    nodes
}

fn is_web_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn read_to_string(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|err| err.to_string())?;
    let mut text = String::new();
    file.read_to_string(&mut text).map_err(|err| err.to_string())?;
    Ok(text)
}

pub fn store_password_csv(profile_dir: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    let dest = profile_dir.join("imports").join("passwords.csv");
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    fs::write(&dest, bytes).map_err(|err| err.to_string())?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, body: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, body).unwrap();
    }

    #[test]
    fn detection_settings_copy_and_close_plan() {
        let dir = crate::util::test_dir("migrate");
        let local = dir.join("Local");
        let roaming = dir.join("Roaming");
        let brave = local.join("BraveSoftware").join("Brave-Browser").join("User Data");
        let chrome = local.join("Google").join("Chrome").join("User Data");
        let firefox = roaming.join("Mozilla").join("Firefox");
        write(&brave.join("Local State"), "{}");
        write(&brave.join("Default").join("Preferences"), "{}");
        write(&chrome.join("Default").join("Bookmarks"), r#"{"roots":{}}"#);
        write(&firefox.join("profiles.ini"), "[Profile0]\nName=Dean\nIsRelative=1\nPath=Profiles/dean\nDefault=1\n");
        write(&firefox.join("Profiles").join("dean").join("places.sqlite"), "not yet");
        let found = detect_installed(&local, &roaming);
        let ids: Vec<_> = found.iter().map(|browser| browser.id.as_str()).collect();
        assert!(ids.contains(&"brave"));
        assert!(ids.contains(&"chrome"));
        assert!(ids.contains(&"firefox"));
        assert!(!ids.contains(&"edge"));

        let id = "nngceckbapebfimnlniiiahkandclblb";
        let profile = brave.join("Default");
        write(
            &profile.join("Extensions").join(id).join("1.0.0").join("manifest.json"),
            r#"{"name":"Bitwarden","manifest_version":3,"key":"MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8A"}"#,
        );
        write(
            &profile.join("Preferences"),
            &format!(r#"{{"extensions":{{"settings":{{"{id}":{{"location":1,"state":1}}}}}}}}"#),
        );
        let level = profile.join("IndexedDB").join(format!("chrome-extension_{id}_0.indexeddb.leveldb"));
        write(&level.join("CURRENT"), "MANIFEST-000001");
        write(&level.join("LOCK"), "locked");
        write(&profile.join("Local Extension Settings").join(id).join("000003.log"), "vault.example");
        write(&profile.join("Local Extension Settings").join(id).join("LOCK"), "nope");
        let before = fs::read(&level.join("LOCK")).unwrap();
        let ext = dir.join("extensions");
        let dest = dir.join("Doogle").join("Default");
        let report = migrate_browsers(&["brave".into()], &local, &roaming, &ext, &dest);
        assert!(report.extensions_copied >= 1);
        assert!(report.locks_skipped >= 2);
        assert!(report.settings_files >= 2);
        let manifest = fs::read_to_string(ext.join(format!("brave-{id}")).join("manifest.json")).unwrap();
        assert!(manifest.contains("\"key\""));
        assert!(dest.join("Local Extension Settings").join(id).join("000003.log").is_file());
        assert!(!dest.join("Local Extension Settings").join(id).join("LOCK").exists());
        assert!(!dest.join("IndexedDB").join(format!("chrome-extension_{id}_0.indexeddb.leveldb")).join("LOCK").exists());
        assert_eq!(fs::read(&level.join("LOCK")).unwrap(), before);
        assert!(report.lines.iter().any(|line| line.contains("Brave")));

        let running = parse_tasklist_csv("\"brave.exe\",\"4242\",\"Console\",\"1\",\"20 K\"\r\n\"DooglePro.exe\",\"7\",\"Console\",\"1\",\"10 K\"\r\n");
        assert_eq!(running[0], ("brave.exe".into(), 4242));
        let names: Vec<String> = running.iter().map(|(name, _)| name.clone()).collect();
        let plan = processes_to_close(&["brave".into(), "chrome".into()], &names);
        assert_eq!(plan, vec!["brave.exe".to_string(), "dooglepro.exe".to_string()]);
        let quiet = processes_to_close(&["chrome".into()], &["chrome.exe".into()]);
        assert_eq!(quiet, vec!["chrome.exe".to_string()]);
    }

    #[test]
    fn firefox_places_import_is_read_only() {
        let dir = crate::util::test_dir("migrate-fx");
        let conn = Connection::open(dir.join("places.sqlite")).unwrap();
        conn.execute_batch(
            "CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url TEXT);
             CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER, parent INTEGER, title TEXT);
             INSERT INTO moz_places (id, url) VALUES (1, 'https://vault.example/');
             INSERT INTO moz_bookmarks (id, type, fk, parent, title) VALUES
               (1, 2, NULL, 0, 'root'),
               (2, 2, NULL, 1, 'toolbar'),
               (3, 1, 1, 2, 'Vault');",
        )
        .unwrap();
        drop(conn);
        let before = fs::read(dir.join("places.sqlite")).unwrap();
        let roots = firefox_bookmarks(&dir.join("places.sqlite")).unwrap();
        assert_eq!(fs::read(dir.join("places.sqlite")).unwrap(), before);
        assert_eq!(roots.bar.len(), 1);
        assert_eq!(roots.bar[0].url.as_deref(), Some("https://vault.example/"));
        let csv = store_password_csv(&dir.join("profile"), b"name,url,username,password\n").unwrap();
        assert!(csv.ends_with("passwords.csv"));
    }
}
