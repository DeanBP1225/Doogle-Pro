//! Version ordering for Chromium tags (`159.0.8154.58-1.1`) and Doogle Pro
//! releases (`1.0.3-rc1`). A hyphen suffix that contains a letter is a SemVer
//! pre-release, so `1.0.3` is newer than `1.0.3-rc1`. A purely numeric suffix
//! stays a Chromium revision, so `159.0.8154.58-1.2` is newer than `-1.1`.

use std::cmp::Ordering;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Num(u64),
    Text(String),
}

pub fn is_prerelease(version: &str) -> bool {
    split_release(version).1.is_some()
}

pub fn cmp_versions(left: &str, right: &str) -> Ordering {
    let (left_core, left_pre) = split_release(left);
    let (right_core, right_pre) = split_release(right);
    let core = cmp_parts(&parts(&left_core), &parts(&right_core));
    if core != Ordering::Equal {
        return core;
    }
    match (left_pre, right_pre) {
        (None, None) => Ordering::Equal,
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (Some(left_pre), Some(right_pre)) => cmp_parts(&pre_parts(&left_pre), &pre_parts(&right_pre)),
    }
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    cmp_versions(candidate, current) == Ordering::Greater
}

/// `1.0.3-rc1` becomes `1.0.3.0` for VERSIONINFO and the application manifest.
pub fn windows_file_version(version: &str) -> String {
    let numeric = version
        .trim()
        .trim_start_matches('v')
        .split(['-', '+'])
        .next()
        .unwrap_or("0");
    let mut parts: Vec<&str> = numeric
        .split('.')
        .filter(|part| !part.is_empty() && part.chars().all(|ch| ch.is_ascii_digit()))
        .collect();
    if parts.is_empty() {
        parts.push("0");
    }
    while parts.len() < 4 {
        parts.push("0");
    }
    parts.truncate(4);
    parts.join(".")
}

fn split_release(version: &str) -> (String, Option<String>) {
    let version = version
        .trim()
        .trim_start_matches('v')
        .split('+')
        .next()
        .unwrap_or("")
        .trim();
    if let Some((core, pre)) = version.split_once('-') {
        if pre.chars().any(|ch| ch.is_ascii_alphabetic()) {
            return (core.to_string(), Some(pre.to_string()));
        }
    }
    (version.to_string(), None)
}

fn parts(version: &str) -> Vec<Part> {
    version
        .split(|ch: char| ch == '.' || ch == '-')
        .filter(|part| !part.is_empty())
        .map(part_value)
        .collect()
}

fn pre_parts(version: &str) -> Vec<Part> {
    version
        .split('.')
        .filter(|part| !part.is_empty())
        .map(part_value)
        .collect()
}

fn part_value(part: &str) -> Part {
    if part.chars().all(|ch| ch.is_ascii_digit()) {
        Part::Num(part.parse().unwrap_or(u64::MAX))
    } else {
        Part::Text(part.to_ascii_lowercase())
    }
}

fn cmp_parts(left: &[Part], right: &[Part]) -> Ordering {
    let len = left.len().max(right.len());
    for index in 0..len {
        let ordering = match (
            left.get(index).cloned().unwrap_or(Part::Num(0)),
            right.get(index).cloned().unwrap_or(Part::Num(0)),
        ) {
            (Part::Num(a), Part::Num(b)) => a.cmp(&b),
            (Part::Text(a), Part::Text(b)) => a.cmp(&b),
            (Part::Num(_), Part::Text(_)) => Ordering::Greater,
            (Part::Text(_), Part::Num(_)) => Ordering::Less,
        };
        if ordering != Ordering::Equal {
            return ordering;
        }
    }
    Ordering::Equal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_chromium_revisions_and_app_versions() {
        assert_eq!(cmp_versions("1.0.0", "1.0.0"), Ordering::Equal);
        assert_eq!(cmp_versions("1.0", "1.0.0"), Ordering::Equal);
        assert!(is_newer("1.0.1", "1.0.0"));
        assert!(is_newer("1.0.2", "1.0.1"));
        assert!(is_newer("1.10.0", "1.9.0"));
        assert!(!is_newer("1.0.0", "1.0.1"));
        assert!(!is_newer("1.0.1", "1.0.2"));
        assert!(is_newer("159.0.8154.58-1.1", "159.0.8154.54-1.1"));
        assert!(is_newer("159.0.8154.58-1.2", "159.0.8154.58-1.1"));
        assert!(!is_newer("159.0.8154.58-1.1", "159.0.8154.58-1.1"));
        assert!(is_newer("v1.2.0", "1.1.9"));
    }

    #[test]
    fn release_candidates_sort_below_the_final_release() {
        assert!(is_prerelease("1.0.3-rc1"));
        assert!(is_prerelease("v1.0.3-rc1"));
        assert!(!is_prerelease("1.0.3"));
        assert!(!is_prerelease("159.0.8154.58-1.1"));
        assert!(is_newer("1.0.3-rc1", "1.0.2"));
        assert!(is_newer("1.0.3", "1.0.3-rc1"));
        assert!(is_newer("1.0.3-rc2", "1.0.3-rc1"));
        assert!(!is_newer("1.0.3-rc1", "1.0.3"));
        assert!(!is_newer("1.0.2", "1.0.3-rc1"));
        assert_eq!(windows_file_version("1.0.3-rc1"), "1.0.3.0");
        assert_eq!(windows_file_version("v1.0.3"), "1.0.3.0");
    }
}
