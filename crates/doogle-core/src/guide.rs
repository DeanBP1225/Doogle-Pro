//! Shortcuts and extension-install guidance surfaced in the control center.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    pub keys: &'static str,
    pub action: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuideStep {
    pub title: &'static str,
    pub body: &'static str,
}

pub fn shortcuts() -> &'static [Shortcut] {
    &[
        Shortcut {
            keys: "Ctrl+J",
            action: "Downloads. Finished files have Open and Show in folder on the download bubble and on chrome://downloads.",
        },
        Shortcut {
            keys: "Ctrl+Shift+B",
            action: "Show or hide the bookmark bar.",
        },
        Shortcut {
            keys: "Ctrl+Shift+O",
            action: "Bookmark manager. Folders imported from Brave stay nested.",
        },
        Shortcut {
            keys: "Ctrl+D",
            action: "Bookmark the current page.",
        },
        Shortcut {
            keys: "F12",
            action: "DevTools. Hardware acceleration stays on unless you turn it off in Settings.",
        },
        Shortcut {
            keys: "Ctrl+Shift+N",
            action: "Incognito window.",
        },
        Shortcut {
            keys: "chrome://extensions",
            action: "Extensions. Ungoogled Chromium supports Chrome extensions; the store helper is a separate step.",
        },
    ]
}

pub fn extension_guide() -> &'static [GuideStep] {
    &[
        GuideStep {
            title: "uBlock Origin from GitHub",
            body: "Use Install uBlock Origin in this control center. Doogle Pro downloads the official Chromium zip from the uBlock Origin GitHub release and checks the SHA-256 published with that release. That is the built-in ad and tracker blocking setup. It does not use the Chrome Web Store.",
        },
        GuideStep {
            title: "Other Chrome extensions",
            body: "Ungoogled Chromium does not ship Google's Web Store button. Open chrome://extensions, turn on Developer mode, then install the Chromium Web Store helper from https://github.com/NeverDecaf/chromium-web-store/releases by dragging the .crx onto the extensions page.",
        },
        GuideStep {
            title: "When Google is contacted",
            body: "Installing an extension from the Chrome Web Store contacts Google for that download. Doogle Pro does not send browsing history, searches, or telemetry to Google, and it does not load Microsoft Edge or WebView2. Brave's files are only read when you import.",
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guidance_covers_store_install_downloads_and_devtools() {
        let text = extension_guide()
            .iter()
            .map(|step| format!("{} {}", step.title, step.body))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("chrome://extensions"));
        assert!(text.contains("Developer mode"));
        assert!(text.contains("NeverDecaf/chromium-web-store"));
        assert!(text.contains("uBlock Origin"));
        assert!(text.contains("SHA-256"));
        assert!(text.contains("WebView2"));
        assert!(!text.to_ascii_lowercase().contains("webview2 runtime"));
        let shortcuts = shortcuts();
        assert!(shortcuts
            .iter()
            .any(|item| item.keys == "Ctrl+J" && item.action.contains("Open")));
        assert!(shortcuts.iter().any(|item| item.keys == "F12"));
        assert!(shortcuts
            .iter()
            .any(|item| item.action.contains("Hardware acceleration")));
    }
}
