//! Chromium bookmark trees. Import merges folders and skips duplicate URLs.

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub name: String,
    pub url: Option<String>,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Roots {
    pub bar: Vec<Node>,
    pub other: Vec<Node>,
    pub mobile: Vec<Node>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImportStats {
    pub added: usize,
    pub skipped: usize,
}

pub fn parse_bookmarks(json_text: &str) -> Result<Roots, String> {
    let value: Value = serde_json::from_str(json_text)
        .map_err(|err| format!("bookmarks file is not valid JSON: {err}"))?;
    let roots = value
        .get("roots")
        .ok_or_else(|| "bookmarks file has no roots".to_string())?;
    Ok(Roots {
        bar: children_of(roots.get("bookmark_bar")),
        other: children_of(roots.get("other")),
        mobile: children_of(roots.get("synced")),
    })
}

fn children_of(node: Option<&Value>) -> Vec<Node> {
    let Some(node) = node else {
        return Vec::new();
    };
    node.get("children")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(parse_node).collect())
        .unwrap_or_default()
}

fn parse_node(value: &Value) -> Option<Node> {
    let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match kind {
        "url" => {
            let url = value
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if url.is_empty() {
                return None;
            }
            Some(Node {
                name,
                url: Some(url.to_string()),
                children: Vec::new(),
            })
        }
        "folder" => {
            let children = value
                .get("children")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(parse_node).collect())
                .unwrap_or_default();
            Some(Node {
                name,
                url: None,
                children,
            })
        }
        _ => None,
    }
}

pub fn merge_roots(dest: &mut Roots, src: &Roots) -> ImportStats {
    let mut seen = HashSet::new();
    collect_urls(&dest.bar, &mut seen);
    collect_urls(&dest.other, &mut seen);
    collect_urls(&dest.mobile, &mut seen);
    let mut stats = ImportStats::default();
    merge_list(&mut dest.bar, &src.bar, &mut seen, &mut stats);
    merge_list(&mut dest.other, &src.other, &mut seen, &mut stats);
    merge_list(&mut dest.mobile, &src.mobile, &mut seen, &mut stats);
    stats
}

fn collect_urls(nodes: &[Node], seen: &mut HashSet<String>) {
    for node in nodes {
        if let Some(url) = &node.url {
            seen.insert(normalize_url(url));
        }
        collect_urls(&node.children, seen);
    }
}

fn normalize_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_ascii_lowercase()
}

fn merge_list(
    dest: &mut Vec<Node>,
    src: &[Node],
    seen: &mut HashSet<String>,
    stats: &mut ImportStats,
) {
    for node in src {
        merge_node(dest, node, seen, stats);
    }
}

fn merge_node(
    dest: &mut Vec<Node>,
    node: &Node,
    seen: &mut HashSet<String>,
    stats: &mut ImportStats,
) {
    if let Some(url) = &node.url {
        if !seen.insert(normalize_url(url)) {
            stats.skipped += 1;
            return;
        }
        dest.push(node.clone());
        stats.added += 1;
        return;
    }
    if let Some(existing) = dest
        .iter_mut()
        .find(|entry| entry.url.is_none() && entry.name == node.name)
    {
        merge_list(&mut existing.children, &node.children, seen, stats);
        return;
    }
    let mut copy = Node {
        name: node.name.clone(),
        url: None,
        children: Vec::new(),
    };
    merge_list(&mut copy.children, &node.children, seen, stats);
    if !copy.children.is_empty() {
        dest.push(copy);
    }
}

pub fn to_chromium_json(roots: &Roots) -> Value {
    let mut next_id = 1u64;
    json!({
        "version": 1,
        "roots": {
            "bookmark_bar": folder_value("Bookmarks bar", &roots.bar, &mut next_id),
            "other": folder_value("Other bookmarks", &roots.other, &mut next_id),
            "synced": folder_value("Mobile bookmarks", &roots.mobile, &mut next_id)
        }
    })
}

fn folder_value(name: &str, children: &[Node], next_id: &mut u64) -> Value {
    let id = alloc(next_id);
    json!({
        "type": "folder",
        "id": id,
        "name": name,
        "date_added": chrome_timestamp(),
        "children": children.iter().map(|node| node_value(node, next_id)).collect::<Vec<_>>()
    })
}

fn node_value(node: &Node, next_id: &mut u64) -> Value {
    let id = alloc(next_id);
    if let Some(url) = &node.url {
        json!({
            "type": "url",
            "id": id,
            "name": node.name,
            "url": url,
            "date_added": chrome_timestamp()
        })
    } else {
        json!({
            "type": "folder",
            "id": id,
            "name": node.name,
            "date_added": chrome_timestamp(),
            "children": node.children.iter().map(|child| node_value(child, next_id)).collect::<Vec<_>>()
        })
    }
}

fn alloc(next_id: &mut u64) -> String {
    let id = *next_id;
    *next_id += 1;
    id.to_string()
}

fn chrome_timestamp() -> String {
    let unix_micros = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_micros())
        .unwrap_or(0);
    // Chromium time is microseconds since 1601-01-01.
    (unix_micros + 11_644_473_600_000_000).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> &'static str {
        r#"{
          "checksum": "ignored",
          "version": 1,
          "roots": {
            "bookmark_bar": {
              "type": "folder",
              "name": "Bookmarks bar",
              "children": [
                {
                  "type": "folder",
                  "name": "Work",
                  "children": [
                    {"type": "url", "name": "Specs", "url": "https://example.com/specs"},
                    {"type": "url", "name": "Home", "url": "https://example.com"}
                  ]
                }
              ]
            },
            "other": {
              "type": "folder",
              "name": "Other bookmarks",
              "children": [
                {"type": "url", "name": "Notes", "url": "https://example.com/notes"}
              ]
            },
            "synced": {
              "type": "folder",
              "name": "Mobile bookmarks",
              "children": [
                {"type": "url", "name": "Phone", "url": "https://example.com/phone"}
              ]
            }
          }
        }"#
    }

    #[test]
    fn preserves_folders_and_skips_duplicate_urls() {
        let parsed = parse_bookmarks(sample()).unwrap();
        assert_eq!(parsed.bar[0].name, "Work");
        assert_eq!(parsed.bar[0].children.len(), 2);
        assert_eq!(
            parsed.other[0].url.as_deref(),
            Some("https://example.com/notes")
        );
        assert_eq!(parsed.mobile[0].name, "Phone");

        let mut dest = Roots::default();
        dest.bar.push(Node {
            name: "Home".into(),
            url: Some("https://example.com/".into()),
            children: Vec::new(),
        });
        let stats = merge_roots(&mut dest, &parsed);
        assert_eq!(stats.added, 3);
        assert_eq!(stats.skipped, 1);
        let work = dest.bar.iter().find(|node| node.name == "Work").unwrap();
        assert_eq!(work.children.len(), 1);
        assert_eq!(
            work.children[0].url.as_deref(),
            Some("https://example.com/specs")
        );
        let encoded = to_chromium_json(&dest);
        assert_eq!(
            encoded["roots"]["bookmark_bar"]["children"][1]["name"],
            "Work"
        );
        assert_eq!(encoded["version"], 1);
    }
}
