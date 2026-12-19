//! Hardened Ungoogled Chromium flags, preferences, and enterprise policies.
//!
//! Policies are also written as JSON for `scripts/install-policies.ps1`, which
//! copies the flat values into HKCU\Software\Policies\Chromium. Address-bar
//! search comes from the Privacy Shield `chrome_settings_overrides` block,
//! because Chromium treats an external write of `default_search_provider_data`
//! as tampering and workgroup PCs ignore `DefaultSearchProvider*` policies.
//! `ShowHomeButton` is written as its own HKCU DWORD so unrelated policy values
//! stay in place. No Google host, Microsoft host, or WebView2 switch is included.

use std::path::Path;

use serde_json::{json, Value};

use crate::search::local_search_template;
use crate::util::merge_json_file;

pub fn hardened_switches(hardware_acceleration: bool) -> Vec<String> {
    let mut switches = vec![
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        "--disable-sync".to_string(),
        "--disable-background-networking".to_string(),
        "--disable-domain-reliability".to_string(),
        "--disable-client-side-phishing-detection".to_string(),
        "--disable-component-update".to_string(),
        "--disable-breakpad".to_string(),
        "--disable-crash-reporter".to_string(),
        "--disable-default-apps".to_string(),
        "--no-pings".to_string(),
        "--no-service-autorun".to_string(),
        "--disable-search-engine-collection".to_string(),
        "--force-webrtc-ip-handling-policy=disable_non_proxied_udp".to_string(),
        format!(
            "--disable-features={}",
            merge_disabled_features(
                "Translate,OptimizationHints,MediaRouter,DialMediaRouteProvider,InterestFeedContentSuggestions,AutofillServerCommunication,CertificateTransparencyComponentUpdater,SafeBrowsing,SafeBrowsingEnhancedProtection,PrivacySandboxAdsAPIs,IdleDetection",
                &["DisableLoadExtensionCommandLineSwitch"],
            )
        ),
        "--enable-features=HttpsFirstBalancedMode,GlobalPrivacyControl".to_string(),
        "--start-maximized".to_string(),
    ];
    if !hardware_acceleration {
        switches.push("--disable-gpu".to_string());
    }
    switches
}

pub struct LaunchInput<'a> {
    pub user_data_dir: &'a Path,
    pub profile_directory: &'a str,
    pub search_port: u16,
    pub download_dir: &'a Path,
    pub ask_where_to_save: bool,
    pub hardware_acceleration: bool,
    pub show_bookmark_bar: bool,
    pub restore_on_startup: bool,
    pub extensions: &'a [String],
    pub urls: &'a [String],
    pub incognito: bool,
    pub password_default: &'a str,
    pub memory_mode: &'a str,
    pub memory_minutes: u32,
    pub keep_awake: &'a [String],
}

pub fn merge_disabled_features(existing: &str, extra: &[&str]) -> String {
    let mut parts: Vec<String> = existing
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect();
    for feature in extra {
        if !parts.iter().any(|part| part == feature) {
            parts.push((*feature).to_string());
        }
    }
    parts.join(",")
}

pub fn password_manager_clash(default_manager: &str) -> bool {
    matches!(default_manager, "bitwarden" | "proton")
}

pub fn memory_discard_minutes(mode: &str, total_bytes: u64) -> u32 {
    match mode {
        "off" => 0,
        "maximum" => 5,
        _ => {
            let gb = total_bytes / (1024 * 1024 * 1024);
            if gb >= 32 {
                60
            } else if gb < 16 {
                15
            } else {
                30
            }
        }
    }
}

pub fn memory_state(mode: &str) -> i64 {
    if mode == "off" {
        0
    } else {
        2
    }
}

pub fn chromium_args(input: &LaunchInput<'_>) -> Vec<String> {
    let mut args = Vec::new();
    args.push(format!("--user-data-dir={}", input.user_data_dir.display()));
    args.push(format!("--profile-directory={}", input.profile_directory));
    args.extend(hardened_switches(input.hardware_acceleration));
    if !input.extensions.is_empty() {
        args.push(format!("--load-extension={}", input.extensions.join(",")));
    }
    if input.incognito {
        args.push("--incognito".to_string());
    }
    args.extend(input.urls.iter().cloned());
    args
}

pub fn managed_policy(input: &LaunchInput<'_>) -> Value {
    json!({
        "HttpsOnlyMode": "force_balanced_enabled",
        "SearchSuggestEnabled": false,
        "SyncDisabled": true,
        "MetricsReportingEnabled": false,
        "SafeBrowsingEnabled": false,
        "SafeBrowsingExtendedReportingEnabled": false,
        "CloudReportingEnabled": false,
        "BrowserSignin": 0,
        "DefaultBrowserSettingEnabled": false,
        "BookmarkBarEnabled": input.show_bookmark_bar,
        "HardwareAccelerationModeEnabled": input.hardware_acceleration,
        "DeveloperToolsAvailability": 1,
        "ShowHomeButton": true,
        "DefaultSearchProviderEnabled": true,
        "DefaultSearchProviderName": "Doogle Search",
        "DefaultSearchProviderKeyword": "doogle",
        "DefaultSearchProviderSearchURL": local_search_template(input.search_port),
        "DefaultSearchProviderSuggestURL": "",
        "PromptForDownloadLocation": input.ask_where_to_save,
        "DownloadDirectory": input.download_dir.display().to_string(),
        "BlockThirdPartyCookies": true,
        "NetworkPredictionOptions": 2,
        "DnsOverHttpsMode": "off",
        "EnableDoNotTrack": true,
        "AutofillAddressEnabled": false,
        "AutofillCreditCardEnabled": false,
        "PasswordManagerEnabled": false,
        "TranslateEnabled": false,
        "BackgroundModeEnabled": false,
        "PrivacySandboxPromptEnabled": false,
        "PrivacySandboxAdTopicsEnabled": false,
        "PrivacySandboxSiteEnabledAdsEnabled": false,
        "PrivacySandboxAdMeasurementEnabled": false
    })
}

pub fn preference_overlay(input: &LaunchInput<'_>) -> Value {
    let builtin_passwords = !password_manager_clash(input.password_default);
    let exceptions: Vec<String> = input
        .keep_awake
        .iter()
        .map(|host| format!("https://{host}"))
        .collect();
    json!({
        "enable_do_not_track": true,
        "https_only_mode_enabled": true,
        "credentials_enable_service": builtin_passwords,
        "safebrowsing": {"enabled": false, "enhanced": false},
        "search": {"suggest_enabled": false},
        "signin": {"allowed": false, "allowed_on_next_startup": false},
        "autofill": {"enabled": false, "profile_enabled": false, "credit_card_enabled": false},
        "translate": {"enabled": false},
        "dns_over_https": {"mode": "off"},
        "webrtc": {"ip_handling_policy": "disable_non_proxied_udp"},
        "net": {"network_prediction_options": 2},
        "profile": {
            "cookie_controls_mode": 1,
            "block_third_party_cookies": true,
            "password_manager_enabled": builtin_passwords,
            "name": input.profile_directory
        },
        "password_manager": {
            "biometric_authentication_before_filling": builtin_passwords
        },
        "performance_tuning": {
            "high_efficiency_mode": {
                "state": memory_state(input.memory_mode),
                "time_before_discard_in_minutes": input.memory_minutes,
                "aggressiveness": if input.memory_mode == "maximum" { 2 } else { 0 }
            },
            "tab_discarding": {
                "exceptions": exceptions
            }
        },
        "privacy_sandbox": {"apis_enabled": false, "apis_enabled_v2": false},
        "extensions": {"ui": {"developer_mode": true}},
        "bookmark_bar": {"show_on_all_tabs": input.show_bookmark_bar},
        "download": {
            "default_directory": input.download_dir.display().to_string(),
            "directory_upgrade": true,
            "prompt_for_download": input.ask_where_to_save
        }
    })
}

/// Chromium hashes these keys and resets them when another program writes them.
pub fn strip_tracked_preferences(prefs: &mut Value) {
    let Some(object) = prefs.as_object_mut() else {
        return;
    };
    object.remove("default_search_provider_data");
    object.remove("homepage");
    object.remove("homepage_is_newtabpage");
    if let Some(session) = object.get_mut("session").and_then(Value::as_object_mut) {
        session.remove("restore_on_startup");
        if session.is_empty() {
            object.remove("session");
        }
    }
}

pub fn show_home_button_reg_args() -> [&'static str; 9] {
    [
        "add",
        r"HKCU\Software\Policies\Chromium",
        "/v",
        "ShowHomeButton",
        "/t",
        "REG_DWORD",
        "/d",
        "1",
        "/f",
    ]
}

/// Sets only `ShowHomeButton`. Other values already under the Chromium policy
/// key are left unchanged. No administrator account is required.
pub fn ensure_show_home_button() -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut command = std::process::Command::new("reg");
        command.args(show_home_button_reg_args());
        crate::process::hide_console_window(&mut command);
        let output = command.output().map_err(|err| err.to_string())?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!(
                "could not enable the Home button: {}",
                String::from_utf8_lossy(&output.stderr)
            ))
        }
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

pub fn local_state_overlay(hardware_acceleration: bool) -> Value {
    json!({
        "hardware_acceleration_mode_enabled": hardware_acceleration
    })
}

pub fn apply_profile_files(
    profile_dir: &Path,
    local_state: &Path,
    policy_path: &Path,
    input: &LaunchInput<'_>,
) -> Result<(), String> {
    if let Some(parent) = profile_dir.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    std::fs::create_dir_all(profile_dir).map_err(|err| err.to_string())?;
    let prefs_path = profile_dir.join("Preferences");
    merge_json_file(&prefs_path, &preference_overlay(input))?;
    let mut prefs = crate::util::read_json_or_empty(&prefs_path)?;
    strip_tracked_preferences(&mut prefs);
    crate::util::write_json(&prefs_path, &prefs)?;
    merge_json_file(
        local_state,
        &local_state_overlay(input.hardware_acceleration),
    )?;
    crate::util::write_json(policy_path, &managed_policy(input))?;
    let _ = ensure_show_home_button();
    Ok(())
}

pub fn policy_values_are_flat(policy: &Value) -> bool {
    let Some(object) = policy.as_object() else {
        return false;
    };
    object.values().all(|value| {
        value.is_string() || value.is_boolean() || value.is_number() || value.is_null()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(dir: &Path) -> LaunchInput<'_> {
        LaunchInput {
            user_data_dir: dir,
            profile_directory: "Default",
            search_port: 47331,
            download_dir: dir,
            ask_where_to_save: false,
            hardware_acceleration: true,
            show_bookmark_bar: true,
            restore_on_startup: true,
            extensions: &[],
            urls: &[],
            incognito: false,
            password_default: "builtin",
            memory_mode: "balanced",
            memory_minutes: 30,
            keep_awake: &[],
        }
    }

    #[test]
    fn flags_policies_and_prefs_are_hardened_and_vendor_free() {
        let switches = hardened_switches(true);
        let joined = switches.join(" ");
        let lower = joined.to_ascii_lowercase();
        assert!(joined.contains("--disable-sync"));
        assert!(joined.contains("--disable-background-networking"));
        assert!(joined.contains("HttpsFirstBalancedMode"));
        assert!(joined.contains("GlobalPrivacyControl"));
        assert!(joined.contains("disable_non_proxied_udp"));
        assert!(!joined.contains("--disable-gpu"));
        assert!(!joined.contains("--disable-dev-tools"));
        assert!(!lower.contains("google.com"));
        assert!(!lower.contains("googleapis"));
        assert!(!lower.contains("microsoft.com"));
        assert!(!lower.contains("webview"));
        assert!(!lower.contains("edge"));
        assert!(hardened_switches(false)
            .iter()
            .any(|flag| flag == "--disable-gpu"));

        let dir = crate::util::test_dir("privacy");
        let launch = input(&dir);
        let policy = managed_policy(&launch);
        let prefs = preference_overlay(&launch);
        let blob = format!("{policy}{prefs}");
        let blob_lower = blob.to_ascii_lowercase();
        assert!(!blob_lower.contains("google.com"));
        assert!(!blob_lower.contains("microsoft.com"));
        assert!(!blob_lower.contains("webview"));
        assert_eq!(policy["HttpsOnlyMode"], "force_balanced_enabled");
        assert_eq!(policy["SyncDisabled"], true);
        assert_eq!(policy["EnableDoNotTrack"], true);
        assert_eq!(policy["BlockThirdPartyCookies"], true);
        assert_eq!(policy["DeveloperToolsAvailability"], 1);
        assert_eq!(policy["HardwareAccelerationModeEnabled"], true);
        assert_eq!(policy["BookmarkBarEnabled"], true);
        assert_eq!(policy["ShowHomeButton"], true);
        assert_eq!(policy["SafeBrowsingEnabled"], false);
        assert_eq!(policy["SearchSuggestEnabled"], false);
        assert!(policy["DefaultSearchProviderSearchURL"]
            .as_str()
            .unwrap()
            .starts_with("http://127.0.0.1:47331/search?q="));
        assert!(policy_values_are_flat(&policy));
        assert_eq!(prefs["enable_do_not_track"], true);
        assert_eq!(prefs["https_only_mode_enabled"], true);
        assert_eq!(prefs["bookmark_bar"]["show_on_all_tabs"], true);
        assert_eq!(prefs["extensions"]["ui"]["developer_mode"], true);
        assert_eq!(prefs["profile"]["block_third_party_cookies"], true);
        assert_eq!(prefs["download"]["prompt_for_download"], false);
        assert!(prefs.get("default_search_provider_data").is_none());
        assert!(prefs.get("homepage").is_none());
        assert!(prefs.get("homepage_is_newtabpage").is_none());
        assert!(prefs.get("session").is_none());
        assert_eq!(
            show_home_button_reg_args(),
            [
                "add",
                r"HKCU\Software\Policies\Chromium",
                "/v",
                "ShowHomeButton",
                "/t",
                "REG_DWORD",
                "/d",
                "1",
                "/f",
            ]
        );
        assert_eq!(prefs["profile"]["block_third_party_cookies"], true);
        assert_eq!(
            local_state_overlay(true)["hardware_acceleration_mode_enabled"],
            true
        );

        let args = chromium_args(&launch);
        assert!(args.iter().any(|arg| arg.starts_with("--user-data-dir=")));
        assert!(!args.iter().any(|arg| arg.contains("WebView2")));
        let disabled = args
            .iter()
            .find(|arg| arg.starts_with("--disable-features="))
            .unwrap();
        assert_eq!(
            args.iter()
                .filter(|arg| arg.starts_with("--disable-features="))
                .count(),
            1
        );
        assert!(disabled.contains("Translate"));
        assert!(disabled.contains("DisableLoadExtensionCommandLineSwitch"));
        assert!(!joined.contains("BackForwardCache"));
        assert_eq!(prefs["credentials_enable_service"], true);
        assert_eq!(prefs["profile"]["password_manager_enabled"], true);
        assert_eq!(
            prefs["password_manager"]["biometric_authentication_before_filling"],
            true
        );
        let mut clash = input(&dir);
        clash.password_default = "bitwarden";
        let clash_prefs = preference_overlay(&clash);
        assert_eq!(clash_prefs["credentials_enable_service"], false);
        assert_eq!(clash_prefs["profile"]["password_manager_enabled"], false);
        assert_eq!(memory_discard_minutes("balanced", 32 * 1024 * 1024 * 1024), 60);
        assert_eq!(memory_discard_minutes("balanced", 8 * 1024 * 1024 * 1024), 15);
        assert_eq!(memory_discard_minutes("maximum", 64 * 1024 * 1024 * 1024), 5);
        assert_eq!(memory_state("off"), 0);
        assert_eq!(memory_state("balanced"), 2);
    }

    #[test]
    fn profile_files_merge_without_dropping_existing_keys() {
        let dir = crate::util::test_dir("privacy-merge");
        let profile = dir.join("Default");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(
            profile.join("Preferences"),
            r#"{"extensions":{"settings":{"abc":{"state":1,"path":"C:\\ext"}},"known_disabled":["abc"]},"homepage":"https://old.example","homepage_is_newtabpage":false,"default_search_provider_data":{"template_url_data":{"url":"https://old.example/?q={searchTerms}"}},"session":{"restore_on_startup":4,"startup_urls":["https://keep.example"]}}"#,
        )
        .unwrap();
        let launch = input(&dir);
        apply_profile_files(
            &profile,
            &dir.join("Local State"),
            &dir.join("policy.json"),
            &launch,
        )
        .unwrap();
        let prefs: Value =
            serde_json::from_str(&std::fs::read_to_string(profile.join("Preferences")).unwrap())
                .unwrap();
        assert_eq!(prefs["extensions"]["settings"]["abc"]["state"], 1);
        assert_eq!(prefs["extensions"]["settings"]["abc"]["path"], "C:\\ext");
        assert_eq!(prefs["extensions"]["known_disabled"][0], "abc");
        assert_eq!(prefs["https_only_mode_enabled"], true);
        assert!(prefs.get("homepage").is_none());
        assert!(prefs.get("homepage_is_newtabpage").is_none());
        assert!(prefs.get("default_search_provider_data").is_none());
        assert!(prefs["session"].get("restore_on_startup").is_none());
        assert_eq!(prefs["session"]["startup_urls"][0], "https://keep.example");
        assert!(dir.join("policy.json").is_file());
        assert_eq!(
            serde_json::from_str::<Value>(
                &std::fs::read_to_string(dir.join("Local State")).unwrap()
            )
            .unwrap()["hardware_acceleration_mode_enabled"],
            true
        );
    }
}
