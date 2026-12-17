//! Small file helpers shared by the launcher.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::Value;

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
    }
    let tmp = tmp_sibling(path);
    {
        let mut file = File::create(&tmp).map_err(|err| err.to_string())?;
        file.write_all(bytes).map_err(|err| err.to_string())?;
        file.sync_all().map_err(|err| err.to_string())?;
    }
    fs::rename(&tmp, path).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        err.to_string()
    })
}

pub fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|err| err.to_string())?;
    write_atomic(path, text.as_bytes())
}

pub fn append_log(path: &Path, message: &str) {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{secs} {message}");
    }
}

fn tmp_sibling(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

/// Deep-merge `overlay` onto `base`. Objects merge key by key. Arrays and
/// scalars in the overlay replace the base value.
pub fn merge_json(base: &mut Value, overlay: &Value) {
    match (base, overlay) {
        (Value::Object(dest), Value::Object(src)) => {
            for (key, value) in src {
                let slot = dest.entry(key.clone()).or_insert(Value::Null);
                merge_json(slot, value);
            }
        }
        (dest, src) => *dest = src.clone(),
    }
}

pub fn read_json_or_empty(path: &Path) -> Result<Value, String> {
    if !path.exists() {
        return Ok(Value::Object(serde_json::Map::new()));
    }
    let text = fs::read_to_string(path).map_err(|err| err.to_string())?;
    if text.trim().is_empty() {
        return Ok(Value::Object(serde_json::Map::new()));
    }
    serde_json::from_str(&text)
        .map_err(|err| format!("{} is not valid JSON: {err}", path.display()))
}

pub fn merge_json_file(path: &Path, overlay: &Value) -> Result<(), String> {
    let mut base = read_json_or_empty(path)?;
    if !base.is_object() {
        base = Value::Object(serde_json::Map::new());
    }
    merge_json(&mut base, overlay);
    write_json(path, &base)
}

#[cfg(test)]
pub(crate) fn test_dir(name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("doogle-pro-{name}-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn atomic_write_replaces_and_merges_objects() {
        let dir = test_dir("util");
        let path = dir.join("prefs.json");
        write_json(&path, &json!({"keep": 1, "nested": {"a": 1, "b": 2}})).unwrap();
        merge_json_file(&path, &json!({"nested": {"b": 9, "c": 3}, "added": true})).unwrap();
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["keep"], 1);
        assert_eq!(value["nested"]["a"], 1);
        assert_eq!(value["nested"]["b"], 9);
        assert_eq!(value["nested"]["c"], 3);
        assert_eq!(value["added"], true);
        assert!(!dir.join("prefs.json.tmp").exists());
    }

    #[test]
    fn log_appends_a_line_without_printing() {
        let dir = test_dir("log");
        let path = dir.join("launcher.log");
        append_log(&path, "browser started");
        append_log(&path, "browser exited");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("browser started"));
        assert!(text.contains("browser exited"));
    }
}
