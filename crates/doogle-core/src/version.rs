//! Numeric version ordering for Chromium tags (`159.0.8154.58-1.1`) and
//! Doogle Pro releases (`1.0.0`). Hyphens are revision separators, not
//! semver pre-release markers. The beta channel is a separate field.

use std::cmp::Ordering;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Num(u64),
    Text(String),
}

fn parts(version: &str) -> Vec<Part> {
    version
        .trim()
        .trim_start_matches('v')
        .split(|ch: char| ch == '.' || ch == '-' || ch == '+')
        .filter(|part| !part.is_empty())
        .map(|part| {
            if part.chars().all(|ch| ch.is_ascii_digit()) {
                Part::Num(part.parse().unwrap_or(u64::MAX))
            } else {
                Part::Text(part.to_ascii_lowercase())
            }
        })
        .collect()
}

pub fn cmp_versions(left: &str, right: &str) -> Ordering {
    let left_parts = parts(left);
    let right_parts = parts(right);
    let len = left_parts.len().max(right_parts.len());
    for index in 0..len {
        let ordering = match (
            left_parts.get(index).cloned().unwrap_or(Part::Num(0)),
            right_parts.get(index).cloned().unwrap_or(Part::Num(0)),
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

pub fn is_newer(candidate: &str, current: &str) -> bool {
    cmp_versions(candidate, current) == Ordering::Greater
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
}
