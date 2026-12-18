//! Doogle Pro core.
//!
//! `DooglePro.exe` is a Rust launcher. Pages are rendered by an official
//! Windows x64 Ungoogled Chromium build that this crate downloads, checks,
//! stages, and rolls back. The launcher does not use Google services or
//! Microsoft WebView2.

#![deny(unsafe_code)]

pub mod app;
pub mod blocking;
pub mod bookmarks;
pub mod brave;
pub mod checksum;
pub mod clearfeed;
pub mod cli;
pub mod control;
pub mod diagnostics;
pub mod engine;
pub mod extid;
pub mod fetch;
pub mod guide;
pub mod icon;
pub mod install;
pub mod migrate;
pub mod paths;
pub mod peicon;
pub mod privacy;
pub mod process;
pub mod releases;
pub mod search;
pub mod settings;
pub mod shield;
pub mod themes;
pub mod updates;
pub mod util;
pub mod version;

#[cfg(windows)]
#[allow(unsafe_code)]
pub mod winicon;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const CHANNEL: &str = "beta";
