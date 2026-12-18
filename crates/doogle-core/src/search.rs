//! DuckDuckGo is the built-in public search. A configured self-hosted SearXNG
//! instance is used only while it answers; otherwise the query goes to the fallback.

use std::time::{Duration, Instant};

use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchEngine {
    DuckDuckGo,
    Brave,
    Startpage,
    Mojeek,
    Searxng,
}

/// Older name kept so existing call sites stay readable.
pub type SearchChoice = SearchEngine;

#[derive(Debug, Clone)]
pub struct ProbeCache {
    pub url: String,
    pub reachable: bool,
    pub checked: Instant,
}

pub fn normalize_searxng(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut url = Url::parse(trimmed).ok()?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return None;
    }
    if url.host_str().is_none() {
        return None;
    }
    url.set_query(None);
    url.set_fragment(None);
    let mut text = url.to_string();
    if text.ends_with('/') {
        text.pop();
    }
    Some(text)
}

pub fn parse_engine(value: &str) -> Option<SearchEngine> {
    match value.trim() {
        "duckduckgo" => Some(SearchEngine::DuckDuckGo),
        "brave" => Some(SearchEngine::Brave),
        "startpage" => Some(SearchEngine::Startpage),
        "mojeek" => Some(SearchEngine::Mojeek),
        "searxng" => Some(SearchEngine::Searxng),
        _ => None,
    }
}

pub fn engine_id(engine: SearchEngine) -> &'static str {
    match engine {
        SearchEngine::DuckDuckGo => "duckduckgo",
        SearchEngine::Brave => "brave",
        SearchEngine::Startpage => "startpage",
        SearchEngine::Mojeek => "mojeek",
        SearchEngine::Searxng => "searxng",
    }
}

pub fn engine_label(engine: SearchEngine) -> &'static str {
    match engine {
        SearchEngine::DuckDuckGo => "DuckDuckGo",
        SearchEngine::Brave => "Brave Search",
        SearchEngine::Startpage => "Startpage",
        SearchEngine::Mojeek => "Mojeek",
        SearchEngine::Searxng => "Your own SearXNG",
    }
}

/// An empty engine keeps the old rule: a saved SearXNG URL is used, otherwise DuckDuckGo.
pub fn resolve_engine(configured: &str, searxng_url: &str) -> SearchEngine {
    parse_engine(configured).unwrap_or(if normalize_searxng(searxng_url).is_some() {
        SearchEngine::Searxng
    } else {
        SearchEngine::DuckDuckGo
    })
}

pub fn choose_search(engine: SearchEngine, fallback: SearchEngine, reachable: bool) -> SearchEngine {
    if engine == SearchEngine::Searxng && !reachable {
        if fallback == SearchEngine::Searxng {
            SearchEngine::DuckDuckGo
        } else {
            fallback
        }
    } else {
        engine
    }
}

pub fn search_url(choice: SearchEngine, searxng_base: Option<&str>, query: &str) -> String {
    let encoded = encode_query(query);
    match choice {
        SearchEngine::DuckDuckGo => format!("https://duckduckgo.com/?q={encoded}"),
        SearchEngine::Brave => format!("https://search.brave.com/search?q={encoded}"),
        SearchEngine::Startpage => format!("https://www.startpage.com/do/search?query={encoded}"),
        SearchEngine::Mojeek => format!("https://www.mojeek.com/search?q={encoded}"),
        SearchEngine::Searxng => {
            let base = searxng_base.unwrap_or("");
            if base.trim_end_matches('/').ends_with("/search") {
                format!("{base}?q={encoded}")
            } else {
                format!("{base}/search?q={encoded}")
            }
        }
    }
}

pub fn local_search_template(port: u16) -> String {
    format!("http://127.0.0.1:{port}/search?q={{searchTerms}}")
}

pub fn encode_query(query: &str) -> String {
    let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    encoded.replace('+', "%20")
}

/// curl `--write-out '%{http_code}'` uses `000` when it never got a response.
pub fn http_status_means_reachable(code: &str) -> bool {
    let code = code.trim();
    if code.len() != 3 || !code.chars().all(|ch| ch.is_ascii_digit()) {
        return false;
    }
    code != "000"
}

impl ProbeCache {
    pub fn lookup(
        &mut self,
        url: &str,
        ttl: Duration,
        mut probe: impl FnMut(&str) -> bool,
    ) -> bool {
        if self.url == url && self.checked.elapsed() < ttl {
            return self.reachable;
        }
        let reachable = probe(url);
        self.url = url.to_string();
        self.reachable = reachable;
        self.checked = Instant::now();
        reachable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duckduckgo_is_the_default_and_the_fallback() {
        assert_eq!(
            resolve_engine("", ""),
            SearchEngine::DuckDuckGo
        );
        assert_eq!(
            resolve_engine("brave", ""),
            SearchEngine::Brave
        );
        assert!(normalize_searxng("").is_none());
        assert!(normalize_searxng("search.lan").is_none());
        assert!(normalize_searxng("ftp://files.example/search").is_none());
        let configured = normalize_searxng(" https://search.example/ ").unwrap();
        assert_eq!(configured, "https://search.example");
        assert_eq!(resolve_engine("", &configured), SearchEngine::Searxng);
        assert_eq!(
            choose_search(SearchEngine::Searxng, SearchEngine::DuckDuckGo, false),
            SearchEngine::DuckDuckGo
        );
        assert_eq!(
            choose_search(SearchEngine::Searxng, SearchEngine::Brave, false),
            SearchEngine::Brave
        );
        assert_eq!(
            choose_search(SearchEngine::Searxng, SearchEngine::DuckDuckGo, true),
            SearchEngine::Searxng
        );
        assert_eq!(
            search_url(SearchEngine::DuckDuckGo, None, "rust browser"),
            "https://duckduckgo.com/?q=rust%20browser"
        );
        assert_eq!(
            search_url(SearchEngine::Brave, None, "privacy"),
            "https://search.brave.com/search?q=privacy"
        );
        assert_eq!(
            search_url(SearchEngine::Startpage, None, "privacy"),
            "https://www.startpage.com/do/search?query=privacy"
        );
        assert_eq!(
            search_url(SearchEngine::Mojeek, None, "privacy"),
            "https://www.mojeek.com/search?q=privacy"
        );
        assert_eq!(
            search_url(SearchEngine::Searxng, Some(&configured), "a&b"),
            "https://search.example/search?q=a%26b"
        );
        let with_path = normalize_searxng("https://search.example/search").unwrap();
        assert_eq!(
            search_url(SearchEngine::Searxng, Some(&with_path), "q"),
            "https://search.example/search?q=q"
        );
        assert_eq!(
            local_search_template(47331),
            "http://127.0.0.1:47331/search?q={searchTerms}"
        );
        assert!(http_status_means_reachable("200"));
        assert!(http_status_means_reachable("404"));
        assert!(http_status_means_reachable("401"));
        assert!(!http_status_means_reachable("000"));
        assert!(!http_status_means_reachable(""));
    }

    #[test]
    fn reachability_cache_does_not_probe_again_inside_the_ttl() {
        let mut cache = ProbeCache {
            url: String::new(),
            reachable: false,
            checked: Instant::now() - Duration::from_secs(60),
        };
        let mut calls = 0;
        let first = cache.lookup("https://search.example", Duration::from_secs(30), |_| {
            calls += 1;
            true
        });
        let second = cache.lookup("https://search.example", Duration::from_secs(30), |_| {
            calls += 1;
            false
        });
        assert!(first && second);
        assert_eq!(calls, 1);
    }
}
