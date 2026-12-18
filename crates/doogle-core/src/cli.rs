//! Command line for `DooglePro.exe`.

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Launch,
    Settings,
    CheckUpdates,
    ExportDiagnostics,
    ImportBrave,
    Version,
    Help,
    PrintFlags,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cli {
    pub action: Action,
    pub urls: Vec<String>,
    pub data_dir: Option<PathBuf>,
    pub private: bool,
    pub note: Option<String>,
    pub diagnostics_out: Option<PathBuf>,
    pub brave_profile: Option<String>,
}

pub fn help_text() -> String {
    format!(
        "Doogle Pro {} (beta)\n\
     \n\
     Usage:\n\
       DooglePro.exe [url]\n\
       DooglePro.exe --settings\n\
       DooglePro.exe --private [url]\n\
       DooglePro.exe --check-updates\n\
       DooglePro.exe --import-brave [--brave-profile Name]\n\
       DooglePro.exe --export-diagnostics feedback.zip [--note \"what happened\"]\n\
       DooglePro.exe --print-flags\n\
       DooglePro.exe --version\n\
     \n\
     DuckDuckGo is the default search engine until you choose Brave Search, Startpage, Mojeek, or your own self-hosted SearXNG address.\n\
     Double-clicking opens the browser with no console window. Starting Doogle Pro again opens another window.\n\
     The background launcher exits when the browser exits. Notes are in launcher.log in the data directory.\n\
     Data lives in %APPDATA%\\DooglePro, or beside the exe when a portable file is present.\n\
     DOOGLE_PRO_HOME and --data-dir override that location.\n",
        crate::VERSION
    )
}

pub fn parse_args(args: &[String]) -> Result<Cli, String> {
    let mut cli = Cli {
        action: Action::Launch,
        urls: Vec::new(),
        data_dir: None,
        private: false,
        note: None,
        diagnostics_out: None,
        brave_profile: None,
    };
    let mut index = 1;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "--help" | "-h" | "/?" => cli.action = Action::Help,
            "--version" | "-V" => set_action(&mut cli, Action::Version)?,
            "--settings" => set_action(&mut cli, Action::Settings)?,
            "--check-updates" => set_action(&mut cli, Action::CheckUpdates)?,
            "--print-flags" => set_action(&mut cli, Action::PrintFlags)?,
            "--import-brave" => set_action(&mut cli, Action::ImportBrave)?,
            "--private" => cli.private = true,
            "--data-dir" => {
                index += 1;
                cli.data_dir = Some(PathBuf::from(required(args, index, "--data-dir")?));
            }
            "--export-diagnostics" => {
                set_action(&mut cli, Action::ExportDiagnostics)?;
                index += 1;
                cli.diagnostics_out = Some(PathBuf::from(required(
                    args,
                    index,
                    "--export-diagnostics",
                )?));
            }
            "--note" => {
                index += 1;
                cli.note = Some(required(args, index, "--note")?);
            }
            "--brave-profile" => {
                index += 1;
                cli.brave_profile = Some(required(args, index, "--brave-profile")?);
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown argument {other}. Try --help"));
            }
            other => cli.urls.push(other.to_string()),
        }
        index += 1;
    }
    Ok(cli)
}

fn set_action(cli: &mut Cli, action: Action) -> Result<(), String> {
    if cli.action != Action::Launch && cli.action != action {
        return Err("choose one of --settings, --check-updates, --import-brave, --export-diagnostics, --print-flags, or --version".into());
    }
    cli.action = action;
    Ok(())
}

fn required(args: &[String], index: usize, flag: &str) -> Result<String, String> {
    args.get(index)
        .filter(|value| !value.starts_with('-'))
        .cloned()
        .ok_or_else(|| format!("{flag} needs a value"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|item| (*item).to_string()).collect()
    }

    #[test]
    fn parses_launch_settings_and_diagnostics() {
        let launch = parse_args(&args(&["DooglePro.exe"])).unwrap();
        assert_eq!(launch.action, Action::Launch);
        assert!(!launch.private);
        let settings = parse_args(&args(&[
            "DooglePro.exe",
            "--private",
            "--settings",
            "https://example.com",
        ]))
        .unwrap();
        assert_eq!(settings.action, Action::Settings);
        assert!(settings.private);
        assert_eq!(settings.urls, vec!["https://example.com".to_string()]);
        let export = parse_args(&args(&[
            "DooglePro.exe",
            "--export-diagnostics",
            "out.zip",
            "--note",
            "search failed",
            "--data-dir",
            "C:\\data",
        ]))
        .unwrap();
        assert_eq!(export.action, Action::ExportDiagnostics);
        assert_eq!(export.note.as_deref(), Some("search failed"));
        assert!(export.data_dir.unwrap().to_string_lossy().contains("data"));
        assert!(parse_args(&args(&["DooglePro.exe", "--nope"])).is_err());
        assert!(help_text().contains("DuckDuckGo"));
        assert!(help_text().contains("portable"));
        assert!(!help_text().contains("stay open"));
        assert!(help_text().contains("launcher.log"));
    }
}
