# Doogle Pro

<img src="assets/icons/doogle-icon-128.png" alt="Doogle Pro mascot, a Blenheim Cavalier King Charles Spaniel" width="128" height="128">

Doogle Pro is a privacy-first browser for Windows. A small Rust launcher starts official [Ungoogled Chromium](https://github.com/ungoogled-software/ungoogled-chromium-windows). It does not use Google services, Microsoft Edge, or WebView2.

**Download Doogle Pro 1.0.6:** [github.com/DeanBP1225/Doogle-Pro/releases/latest](https://github.com/DeanBP1225/Doogle-Pro/releases/latest)

## Install

1. Download `DooglePro-Installer-1.0.6-windows-x64.zip` from the [latest release](https://github.com/DeanBP1225/Doogle-Pro/releases/latest).
2. Unzip it and run `DoogleProSetup.exe`.
3. The first time, choose the install folder, shortcuts, search engine, and password manager. Setup saves those choices in `%AppData%\DooglePro\installer.ini`.
4. The first launch of Doogle Pro downloads Ungoogled Chromium, checks its published SHA-256, and then opens the browser.

The default install folder is `%LocalAppData%\DooglePro`. Bookmarks and settings stay in `%AppData%\DooglePro`. No administrator password is required.

A portable zip, `DooglePro-Portable-1.0.6-windows-x64.zip`, can be unzipped anywhere. It contains a `DooglePro` folder. If a file named `portable` sits next to `DooglePro.exe`, data stays in a `data` folder beside the program.

## Upgrade

Open **Check for Updates** in the Control Center, then **Download and install update**. About shows whether a Chromium update is downloaded, failed, or waiting for the next start. Doogle Pro looks at [DeanBP1225/Doogle-Pro](https://github.com/DeanBP1225/Doogle-Pro/releases/latest), verifies `SHA256SUMS.txt` when the release includes it, and opens setup.

On an upgrade, Welcome shows the version change, for example `Upgrade: v1.0.5 → v1.0.6`. **Quick Upgrade (use saved settings)** installs with the choices already saved in `installer.ini`. **Customize Options...** opens the options step. Browser import stays off unless you turn it on again.

You can point the updater at another GitHub repository from the Control Center or `installer.ini` if you publish your own fork.

## Features

- DuckDuckGo is the default search engine until you choose Brave Search, Startpage, Mojeek, or your own self-hosted SearXNG address. If configured, your SearXNG instance is used while it answers, and search falls back automatically when it's offline. Typing in the address bar uses that same search. The New Tab search box does too. The toolbar Home button opens Doogle Pro's New Tab page.
- Read-only import of bookmarks, extensions, and extension settings from Brave, Chrome, Edge, Vivaldi, Opera, Firefox, and LibreWolf. The other browser's files are not changed.
- Password manager choice: Doogle's built-in manager, Bitwarden or Vaultwarden, and Proton Pass.
- Themes, Memory Saver, and a local Control Center for updates, import, and diagnostics.
- Permanently pinned tabs stay on the left. Refreshing one does not open a second copy.
- Uninstall from Windows Settings removes the program and shortcuts and keeps the profile.

## Building

On Windows, `scripts/package-windows.ps1` runs the tests and writes `dist\DooglePro-Portable-1.0.6-windows-x64.zip`. Pushing a `v*` tag, or running the Release workflow by hand, builds the Installer and Portable Windows zips and attaches them to the GitHub release with `SHA256SUMS.txt`.

Because Doogle Pro is a free, open-source, unsigned Windows program, Windows Defender SmartScreen may say "Windows protected your PC" the first time you open it. Choose **More info → Run anyway**. You can check the files against `SHA256SUMS.txt` before you run them.
