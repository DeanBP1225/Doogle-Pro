//! Chromium theme packs installed as unpacked extensions.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::util::write_json;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeId {
    BobHudDark,
    DoogleMidnight,
    CleanLight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

#[derive(Debug, Clone, Copy)]
pub struct ThemeColors {
    pub frame: Rgb,
    pub frame_inactive: Rgb,
    pub toolbar: Rgb,
    pub tab_text: Rgb,
    pub tab_background_text: Rgb,
    pub bookmark_text: Rgb,
    pub ntp_background: Rgb,
    pub ntp_text: Rgb,
    pub button_background: Rgb,
    pub omnibox_background: Rgb,
    pub omnibox_text: Rgb,
}

#[derive(Debug, Clone, Copy)]
pub struct ThemePack {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub colors: ThemeColors,
}

pub fn parse_theme_id(value: &str) -> Option<ThemeId> {
    match value.trim() {
        "bob-hud-dark" => Some(ThemeId::BobHudDark),
        "doogle-midnight" => Some(ThemeId::DoogleMidnight),
        "clean-light" => Some(ThemeId::CleanLight),
        _ => None,
    }
}

pub fn theme_by_id(id: ThemeId) -> &'static ThemePack {
    builtin_themes()
        .iter()
        .find(|theme| parse_theme_id(theme.id) == Some(id))
        .expect("built-in theme")
}

pub fn builtin_themes() -> &'static [ThemePack] {
    &BUILTIN_THEMES
}

const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb(r, g, b)
}

static BUILTIN_THEMES: [ThemePack; 3] = [
    ThemePack {
        id: "bob-hud-dark",
        name: "BOB HUD Dark",
        description: "Dark slate and navy with crisp cyan accents.",
        colors: ThemeColors {
            frame: rgb(11, 18, 32),
            frame_inactive: rgb(15, 23, 42),
            toolbar: rgb(17, 24, 39),
            tab_text: rgb(240, 249, 255),
            tab_background_text: rgb(165, 243, 252),
            bookmark_text: rgb(165, 243, 252),
            ntp_background: rgb(7, 11, 20),
            ntp_text: rgb(224, 242, 254),
            button_background: rgb(34, 211, 238),
            omnibox_background: rgb(15, 23, 42),
            omnibox_text: rgb(240, 249, 255),
        },
    },
    ThemePack {
        id: "doogle-midnight",
        name: "Doogle Midnight",
        description: "Deep charcoal and indigo.",
        colors: ThemeColors {
            frame: rgb(18, 16, 32),
            frame_inactive: rgb(22, 18, 42),
            toolbar: rgb(26, 23, 48),
            tab_text: rgb(224, 231, 255),
            tab_background_text: rgb(165, 180, 252),
            bookmark_text: rgb(199, 210, 254),
            ntp_background: rgb(12, 10, 22),
            ntp_text: rgb(224, 231, 255),
            button_background: rgb(129, 140, 248),
            omnibox_background: rgb(22, 18, 42),
            omnibox_text: rgb(224, 231, 255),
        },
    },
    ThemePack {
        id: "clean-light",
        name: "Clean Light",
        description: "Minimal light chrome with a crisp teal accent.",
        colors: ThemeColors {
            frame: rgb(244, 246, 248),
            frame_inactive: rgb(232, 236, 240),
            toolbar: rgb(255, 255, 255),
            tab_text: rgb(17, 24, 39),
            tab_background_text: rgb(71, 85, 105),
            bookmark_text: rgb(15, 23, 42),
            ntp_background: rgb(248, 250, 252),
            ntp_text: rgb(15, 23, 42),
            button_background: rgb(15, 118, 110),
            omnibox_background: rgb(255, 255, 255),
            omnibox_text: rgb(15, 23, 42),
        },
    },
];

pub fn theme_manifest(theme: &ThemePack) -> Value {
    let c = &theme.colors;
    json!({
        "manifest_version": 3,
        "name": theme.name,
        "version": "1.0.0",
        "description": theme.description,
        "theme": {
            "colors": {
                "frame": rgb_array(c.frame),
                "frame_inactive": rgb_array(c.frame_inactive),
                "toolbar": rgb_array(c.toolbar),
                "tab_text": rgb_array(c.tab_text),
                "tab_background_text": rgb_array(c.tab_background_text),
                "bookmark_text": rgb_array(c.bookmark_text),
                "ntp_background": rgb_array(c.ntp_background),
                "ntp_text": rgb_array(c.ntp_text),
                "button_background": rgb_array(c.button_background),
                "omnibox_background": rgb_array(c.omnibox_background),
                "omnibox_text": rgb_array(c.omnibox_text)
            },
            "properties": {
                "ntp_background_alignment": "center",
                "ntp_background_repeat": "no-repeat"
            }
        }
    })
}

fn rgb_array(color: Rgb) -> Value {
    json!([color.0, color.1, color.2])
}

pub fn rgb_hex(color: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", color.0, color.1, color.2)
}

pub fn write_theme_pack(dir: &Path, theme: &ThemePack) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    let manifest = dir.join("manifest.json");
    write_json(&manifest, &theme_manifest(theme))?;
    Ok(dir.to_path_buf())
}

pub fn install_builtin_themes(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    for theme in builtin_themes() {
        let dir = root.join(theme.id);
        write_theme_pack(&dir, theme)?;
        paths.push(dir);
    }
    Ok(paths)
}

pub fn theme_extension_dir(root: &Path, theme_id: &str) -> PathBuf {
    root.join(theme_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_themes_have_the_requested_palettes() {
        let themes = builtin_themes();
        assert_eq!(themes.len(), 3);
        let bob = theme_by_id(ThemeId::BobHudDark);
        assert_eq!(bob.name, "BOB HUD Dark");
        assert!(bob.colors.frame.0 + bob.colors.frame.1 + bob.colors.frame.2 < 120);
        assert!(bob.colors.button_background.1 > 180 && bob.colors.button_background.2 > 180);
        assert!(bob.colors.button_background.0 < 80);
        let midnight = theme_by_id(ThemeId::DoogleMidnight);
        assert!(midnight.colors.frame.2 > midnight.colors.frame.0);
        assert!(midnight.colors.button_background.2 > 200);
        let light = theme_by_id(ThemeId::CleanLight);
        assert_eq!(light.colors.toolbar, Rgb(255, 255, 255));
        assert!(light.colors.tab_text.0 < 40);
        let manifest = theme_manifest(bob);
        assert_eq!(manifest["manifest_version"], 3);
        assert_eq!(manifest["theme"]["colors"]["frame"][0], 11);
        assert!(!manifest.to_string().contains("http"));
        let dir = crate::util::test_dir("themes");
        let installed = install_builtin_themes(&dir).unwrap();
        assert_eq!(installed.len(), 3);
        assert!(dir.join("bob-hud-dark").join("manifest.json").is_file());
        assert!(dir.join("doogle-midnight").join("manifest.json").is_file());
        assert!(dir.join("clean-light").join("manifest.json").is_file());
        assert!(parse_theme_id("nope").is_none());
    }
}
