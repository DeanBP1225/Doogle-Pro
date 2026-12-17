//! HTTP downloads. Release checks go through the system `curl`, which Windows 10
//! and later include, so the launcher does not link a TLS stack of its own.
//! Tests use [`ScriptedFetcher`] and never touch the network.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use crate::process::hide_console_window;
use crate::search::http_status_means_reachable;

pub fn user_agent() -> String {
    format!("DooglePro/{}", env!("CARGO_PKG_VERSION"))
}

pub trait Fetcher: Send {
    fn get_text(&self, url: &str) -> Result<String, String>;
    fn get_to(&self, url: &str, dest: &Path) -> Result<(), String>;
    fn probe_http(&self, url: &str) -> bool;
}

#[derive(Clone)]
pub struct CurlFetcher {
    pub curl: PathBuf,
}

impl CurlFetcher {
    pub fn detect() -> Result<Self, String> {
        let curl = std::env::var_os("DOOGLE_PRO_CURL")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(if cfg!(windows) { "curl.exe" } else { "curl" }));
        let mut probe_cmd = Command::new(&curl);
        probe_cmd.arg("--version");
        hide_console_window(&mut probe_cmd);
        let probe = probe_cmd
            .output()
            .map_err(|err| {
                format!(
                    "curl is required to download Ungoogled Chromium ({err}). Windows 10 and later include curl.exe."
                )
            })?;
        if !probe.status.success() {
            return Err("curl --version failed".into());
        }
        Ok(Self { curl })
    }

    fn output(&self, args: &[String]) -> Result<std::process::Output, String> {
        let mut command = Command::new(&self.curl);
        command.args(args);
        hide_console_window(&mut command);
        command
            .output()
            .map_err(|err| format!("could not run curl: {err}"))
    }
}

impl Fetcher for CurlFetcher {
    fn get_text(&self, url: &str) -> Result<String, String> {
        let output = self.output(&[
            "--fail".into(),
            "--location".into(),
            "--silent".into(),
            "--show-error".into(),
            "--max-time".into(),
            "60".into(),
            "-A".into(),
            user_agent(),
            "-H".into(),
            "Accept: application/vnd.github+json".into(),
            url.to_string(),
        ])?;
        if !output.status.success() {
            return Err(format!(
                "download failed ({}): {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        String::from_utf8(output.stdout).map_err(|err| format!("response was not UTF-8: {err}"))
    }

    fn get_to(&self, url: &str, dest: &Path) -> Result<(), String> {
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        let output = self.output(&[
            "--fail".into(),
            "--location".into(),
            "--silent".into(),
            "--show-error".into(),
            "--retry".into(),
            "2".into(),
            "--max-time".into(),
            "900".into(),
            "-A".into(),
            user_agent(),
            "-o".into(),
            dest.display().to_string(),
            url.to_string(),
        ])?;
        if !output.status.success() {
            let _ = fs::remove_file(dest);
            return Err(format!(
                "download failed ({}): {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(())
    }

    fn probe_http(&self, url: &str) -> bool {
        let null_device = if cfg!(windows) { "NUL" } else { "/dev/null" };
        let Ok(output) = self.output(&[
            "--silent".into(),
            "--location".into(),
            "--max-time".into(),
            "4".into(),
            "--output".into(),
            null_device.into(),
            "--write-out".into(),
            "%{http_code}".into(),
            "-A".into(),
            user_agent(),
            url.to_string(),
        ]) else {
            return false;
        };
        http_status_means_reachable(&String::from_utf8_lossy(&output.stdout))
    }
}

#[derive(Default)]
pub struct ScriptedFetcher {
    pub texts: HashMap<String, String>,
    pub files: HashMap<String, Vec<u8>>,
    pub probes: HashMap<String, bool>,
    pub hits: Mutex<Vec<String>>,
}

impl ScriptedFetcher {
    fn hit(&self, url: &str) {
        if let Ok(mut hits) = self.hits.lock() {
            hits.push(url.to_string());
        }
    }
}

impl Fetcher for ScriptedFetcher {
    fn get_text(&self, url: &str) -> Result<String, String> {
        self.hit(url);
        self.texts
            .get(url)
            .cloned()
            .ok_or_else(|| format!("no scripted response for {url}"))
    }

    fn get_to(&self, url: &str, dest: &Path) -> Result<(), String> {
        self.hit(url);
        let bytes = self
            .files
            .get(url)
            .ok_or_else(|| format!("no scripted file for {url}"))?;
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        fs::write(dest, bytes).map_err(|err| err.to_string())
    }

    fn probe_http(&self, url: &str) -> bool {
        self.hit(url);
        self.probes.get(url).copied().unwrap_or(false)
    }
}
