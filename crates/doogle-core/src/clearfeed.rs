//! Opt-in Clear Feed extension. It stays off until the installer or Control
//! Center turns it on, and a copy already imported from another browser is
//! not loaded a second time.

use std::fs;
use std::path::Path;

use serde_json::Value;

pub const NAME: &str = "Clear Feed";

const MANIFEST: &str = include_str!("../../../extensions/clear-feed/manifest.json");
const CONTENT: &str = include_str!("../../../extensions/clear-feed/content.js");

pub fn is_clear_feed_manifest(value: &Value) -> bool {
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if name == "clear feed" || name.starts_with("clear feed ") {
        return true;
    }
    value
        .get("key")
        .and_then(Value::as_str)
        .map(|key| key.contains("ClearFeed"))
        .unwrap_or(false)
}

pub fn manifest_at(dir: &Path) -> Option<Value> {
    let text = fs::read_to_string(dir.join("manifest.json")).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn dir_is_clear_feed(dir: &Path) -> bool {
    manifest_at(dir)
        .map(|value| is_clear_feed_manifest(&value))
        .unwrap_or(false)
}

/// Load the bundled copy only when the user opted in and no imported copy is
/// already on the extension path.
pub fn should_load_bundled(enabled: bool, imported_dirs: &[impl AsRef<Path>]) -> bool {
    enabled && !imported_dirs.iter().any(|dir| dir_is_clear_feed(dir.as_ref()))
}

pub fn install(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    write_if_changed(&dir.join("manifest.json"), MANIFEST.as_bytes())?;
    write_if_changed(&dir.join("content.js"), CONTENT.as_bytes())?;
    Ok(())
}

fn write_if_changed(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if path.is_file() && fs::read(path).ok().as_deref() == Some(bytes) {
        return Ok(());
    }
    fs::write(path, bytes).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn clear_feed_stays_off_and_does_not_load_twice() {
        assert!(!should_load_bundled(false, &[] as &[&Path]));
        assert!(should_load_bundled(true, &[] as &[&Path]));
        assert!(is_clear_feed_manifest(&json!({"name": "Clear Feed", "version": "1.0.0"})));
        assert!(is_clear_feed_manifest(&json!({"name": "Clear Feed – Hide Promoted Posts"})));
        assert!(!is_clear_feed_manifest(&json!({"name": "uBlock Origin"})));
        let dir = crate::util::test_dir("clear-feed");
        let imported = dir.join("brave-clearfeed");
        fs::create_dir_all(&imported).unwrap();
        fs::write(imported.join("manifest.json"), r#"{"name":"Clear Feed","version":"1.0.0"}"#).unwrap();
        assert!(dir_is_clear_feed(&imported));
        assert!(!should_load_bundled(true, &[imported.as_path()]));
        let bundled = dir.join("bundled");
        install(&bundled).unwrap();
        install(&bundled).unwrap();
        assert!(dir_is_clear_feed(&bundled));
        assert!(bundled.join("content.js").is_file());
    }
}
