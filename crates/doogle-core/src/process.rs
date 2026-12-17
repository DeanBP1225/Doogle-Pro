//! Starting and probing the Ungoogled Chromium binary.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub fn probe_chrome(chrome: &Path) -> Result<String, String> {
    let mut child = Command::new(chrome)
        .arg("--version")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null())
        .spawn()
        .map_err(|err| format!("could not start {}: {err}", chrome.display()))?;
    let started = Instant::now();
    loop {
        if started.elapsed() > Duration::from_secs(20) {
            let _ = child.kill();
            return Err("engine probe timed out".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut out = String::new();
                if let Some(mut stdout) = child.stdout.take() {
                    let _ = stdout.read_to_string(&mut out);
                }
                if status.success() && !out.trim().is_empty() {
                    return Ok(out.trim().to_string());
                }
                return Err(format!("engine probe failed ({status}): {}", out.trim()));
            }
            Ok(None) => thread::sleep(Duration::from_millis(30)),
            Err(err) => return Err(err.to_string()),
        }
    }
}

pub fn spawn_detached(program: &Path, args: &[String]) -> Result<(), String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    command
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("could not start {}: {err}", program.display()))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn probe_reads_a_version_line() {
        let dir = crate::util::test_dir("probe");
        let chrome = dir.join("chrome.exe");
        std::fs::write(&chrome, "#!/bin/sh\nprintf 'Chromium 159.0.0\\n'\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&chrome, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let version = probe_chrome(&chrome).unwrap();
        assert!(version.contains("Chromium 159.0.0"));
        std::fs::write(&chrome, "#!/bin/sh\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&chrome, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert!(probe_chrome(&chrome).is_err());
    }
}
