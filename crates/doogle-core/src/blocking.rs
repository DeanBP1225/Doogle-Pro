//! uBlock Origin is installed from its official GitHub zip, then loaded unpacked.

use std::fs;
use std::path::{Path, PathBuf};

use crate::checksum::verify_file;
use crate::engine::extract_zip;
use crate::fetch::Fetcher;
use crate::paths::Layout;
use crate::releases::{
    crx_zip_payload, select_ublock_asset, select_webstore_asset, UBLOCK_RELEASE_API,
    WEBSTORE_RELEASE_API,
};

pub fn find_manifest(root: &Path) -> Option<PathBuf> {
    fn walk(dir: &Path, depth: u32, found: &mut Option<(u32, PathBuf)>) {
        if depth > 5 {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if path.is_file() && name == "manifest.json" {
                let better = found
                    .as_ref()
                    .map(|(existing, _)| depth < *existing)
                    .unwrap_or(true);
                if better {
                    *found = Some((depth, path));
                }
            } else if path.is_dir() {
                walk(&path, depth + 1, found);
            }
        }
    }
    let mut found = None;
    walk(root, 0, &mut found);
    found.map(|(_, path)| path)
}

pub fn ublock_root(extensions_root: &Path) -> PathBuf {
    extensions_root.join("ublock-origin")
}

pub fn installed_ublock_dir(extensions_root: &Path) -> Option<PathBuf> {
    find_manifest(&ublock_root(extensions_root))
        .and_then(|manifest| manifest.parent().map(Path::to_path_buf))
}

pub fn install_ublock(layout: &Layout, fetcher: &dyn Fetcher) -> Result<String, String> {
    let release = fetcher.get_text(UBLOCK_RELEASE_API)?;
    let asset = select_ublock_asset(&release)?;
    let zip_path = layout.updates_root().join(format!(
        "ublock-{}-{}.zip",
        asset.version,
        &asset.sha256[..12]
    ));
    fetcher.get_to(&asset.url, &zip_path)?;
    if let Err(err) = verify_file(&zip_path, &asset.sha256) {
        let _ = fs::remove_file(&zip_path);
        return Err(err);
    }
    let dest = ublock_root(&layout.extensions_root());
    if dest.exists() {
        fs::remove_dir_all(&dest).map_err(|err| err.to_string())?;
    }
    extract_zip(&zip_path, &dest)?;
    if installed_ublock_dir(&layout.extensions_root()).is_none() {
        return Err("uBlock archive does not contain manifest.json".into());
    }
    Ok(asset.version)
}

pub fn install_webstore(layout: &Layout, fetcher: &dyn Fetcher) -> Result<String, String> {
    let release = fetcher.get_text(WEBSTORE_RELEASE_API)?;
    let asset = select_webstore_asset(&release)?;
    let download = layout.updates_root().join(format!(
        "webstore-{}-{}.bin",
        asset.version,
        &asset.sha256[..12]
    ));
    fetcher.get_to(&asset.url, &download)?;
    let bytes = fs::read(&download).map_err(|err| err.to_string())?;
    if let Err(err) = verify_file(&download, &asset.sha256) {
        let _ = fs::remove_file(&download);
        return Err(err);
    }
    let zip_bytes = crx_zip_payload(&bytes)?.to_vec();
    let zip_path = layout.updates_root().join("webstore.zip");
    fs::write(&zip_path, zip_bytes).map_err(|err| err.to_string())?;
    let dest = layout.extensions_root().join("chromium-web-store");
    if dest.exists() {
        fs::remove_dir_all(&dest).map_err(|err| err.to_string())?;
    }
    extract_zip(&zip_path, &dest)?;
    if find_manifest(&dest).is_none() {
        return Err("Chromium Web Store helper archive has no manifest.json".into());
    }
    Ok(asset.version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::ScriptedFetcher;
    use std::io::Write;
    use zip::write::FileOptions;
    use zip::CompressionMethod;
    use zip::ZipWriter;

    #[test]
    fn installs_only_a_checksum_matched_chromium_zip() {
        let dir = crate::util::test_dir("ublock");
        let layout = Layout::new(&dir);
        layout.ensure().unwrap();
        let zip_path = dir.join("u.zip");
        let file = std::fs::File::create(&zip_path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options = FileOptions::default().compression_method(CompressionMethod::Stored);
        writer.start_file("manifest.json", options).unwrap();
        writer
            .write_all(br#"{"manifest_version":3,"name":"uBlock Origin","version":"1.2.3"}"#)
            .unwrap();
        writer.finish().unwrap();
        let bytes = std::fs::read(&zip_path).unwrap();
        let sha = crate::checksum::sha256_hex(&bytes);
        let mut fetcher = ScriptedFetcher::default();
        let url = "https://example.invalid/uBlock0_1.2.3.chromium.zip";
        fetcher.texts.insert(
            UBLOCK_RELEASE_API.into(),
            format!(
                r#"{{"tag_name":"1.2.3","assets":[{{"name":"uBlock0_1.2.3.chromium.zip","browser_download_url":"{url}","digest":"sha256:{sha}"}}]}}"#
            ),
        );
        fetcher.files.insert(url.into(), bytes);
        let version = install_ublock(&layout, &fetcher).unwrap();
        assert_eq!(version, "1.2.3");
        assert!(installed_ublock_dir(&layout.extensions_root()).is_some());
    }
}
