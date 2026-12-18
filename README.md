# Doogle Pro 1.0

Doogle Pro is a privacy-first Windows browser. `DooglePro.exe` is a small Rust launcher. Pages render in official [Ungoogled Chromium](https://github.com/ungoogled-software/ungoogled-chromium-windows) for Windows x64. The launcher does not use Google services and it does not use Microsoft Edge or WebView2.

DuckDuckGo is the search engine on a fresh install, so the app works on any PC with nothing else configured. A personal Doogle SearXNG address can be saved in Settings. Doogle Pro checks that it answers, uses it while it does, and falls back to DuckDuckGo when it does not.

## Share a beta with Dave

Build the portable zip on a Windows machine (or let the Windows CI artifact do it), send `DooglePro-1.0.1-windows-x64.zip`, and have Dave unzip it anywhere. The zip contains a `portable` marker, so bookmarks, the Chromium profile, and the downloaded engine stay in a `data` folder next to `DooglePro.exe`. Nothing is written to a fixed home-LAN address, and nothing has to be installed.

Run `DoogleProSetup.exe` for a four-step dark Doogle Pro wizard: welcome, import and options, a live progress bar, and finish. The default location is `%LocalAppData%\DooglePro`. It can register shortcuts and Default Apps, import bookmarks, extensions, and extension settings from Brave, Chrome, Edge, Vivaldi, Opera, Firefox, or LibreWolf without writing to those browsers, and save the search engine and password-manager choices. DuckDuckGo is the default. Brave Search, Startpage, Mojeek, and Doogle SearXNG are optional. `--silent` installs the defaults with no window, and `--uninstall` removes the program files, shortcuts, and registration while keeping the profile in `%AppData%\DooglePro`.

A zip with a `portable` file next to `DooglePro.exe` still keeps data beside the program instead of installing it.

Dave can also double-click `DooglePro.exe` from a portable zip. No console window opens. The first launch downloads the latest Ungoogled Chromium Windows x64 zip from the official GitHub release, checks the SHA-256 published with that release, and then opens the browser. Search fallback and update checks run in the background and are written to `data\logs\launcher.log`. The launcher exits when the browser process exits. Starting `DooglePro.exe` again opens another browser window.

Feedback is a zip from the control center, or:

```
DooglePro.exe --export-diagnostics feedback.zip --note "what happened"
```

The zip lists versions, the theme, whether a SearXNG URL is configured, and the note. It redacts personal paths, private-network URLs, and email addresses. It does not include history, bookmarks, downloads, or cookies. Send that zip back.

## Everyday use

| Action | How |
| --- | --- |
| Open Doogle Pro | `DooglePro.exe` |
| Control center | `DooglePro.exe --settings` or the home button |
| Private window | `DooglePro.exe --private` |
| Open a URL | `DooglePro.exe https://example.com` |
| Bookmark bar | On by default. `Ctrl+Shift+B` toggles it. `Ctrl+Shift+O` opens the manager. |
| Downloads | `Ctrl+J`. Chromium's download bubble has Open and Show in folder. The folder is this PC's Downloads folder until you change it. |
| DevTools | `F12` |
| Extensions | `chrome://extensions` |
| Hardware acceleration | On unless you turn it off in Settings |

Search from the address bar goes to `http://127.0.0.1:47331/search` inside the launcher. That redirect chooses Doogle SearXNG or DuckDuckGo at the moment of the search. Queries are not written to the launcher log.

## Doogle SearXNG

Settings starts empty, which means DuckDuckGo. Paste the base URL of a SearXNG instance, for example `https://search.example`. Doogle Pro does not ship a home address. If that URL does not answer within a few seconds, the query goes to DuckDuckGo. When it answers again, the next search uses it. No restart is required for that switch.

An invalid value is rejected. `http` and `https` are the only accepted schemes.

## Privacy defaults

The launcher writes Chromium preferences and a flat policy file before the window opens:

- HTTPS-first (`HttpsFirstBalancedMode`, policy `force_balanced_enabled`)
- Global Privacy Control feature flag and Do Not Track
- Sync, metrics, safe browsing, search suggestions, translate, and sign-in off
- Third-party cookies blocked
- WebRTC limited to `disable_non_proxied_udp`
- DNS-over-HTTPS left off, so a private SearXNG name can still resolve
- No Google host and no Microsoft host in the flags or policies
- Profile stored under Doogle Pro's own data directory, not in Chrome's or Brave's

`scripts/install-policies.ps1` copies that policy file into `HKCU\Software\Policies\Chromium` for the current user. Preferences already carry the same defaults when the registry policy is absent. Hardware acceleration stays on. DevTools stay available (`DeveloperToolsAvailability` = allowed).

## Updates

On launch, and from **Check for updates** in the control center, Doogle Pro reads the latest release of `ungoogled-software/ungoogled-chromium-windows`, selects the `*_windows_x64.zip` asset, and refuses the download unless the GitHub asset digest is a SHA-256. A newer build is extracted under `engine/staging` and is not swapped while Chromium is running. The next launch renames it into place, runs `chrome.exe --version`, and if that fails moves the previous build back. A crash during the swap is recovered the same way.

Doogle Pro's own beta channel is separate. Settings has a manifest URL. Leave it empty until a manifest exists. The file looks like this:

```json
{
  "channel": "beta",
  "version": "1.0.1",
  "notes": "What changed.",
  "windows_x64": {
    "url": "https://example.com/DooglePro-1.0.1-windows-x64.zip",
    "sha256": "64 lowercase hex characters"
  }
}
```

A URL without a checksum is rejected. A manifest for another channel is ignored. A matching newer build is downloaded, checked, and left in `data/updates` with `apply-doogle-pro-update.cmd`. Close Doogle Pro, then run that script. It waits, extracts the zip, and starts the new exe. The running copy is not overwritten in place.

## Themes

Three Chromium theme packs are generated under `data/themes` and loaded unpacked:

- **BOB HUD Dark** — dark slate and navy, cyan accents
- **Doogle Midnight** — deep charcoal and indigo
- **Clean Light** — white toolbar, teal accent

Pick one in the control center. It applies the next time the Chromium process starts.

## Brave import

**Import bookmarks and list extensions** reads one Brave profile under `%LOCALAPPDATA%\BraveSoftware\Brave-Browser\User Data`. Set `DOOGLE_PRO_BRAVE_USER_DATA` to point somewhere else. The read uses ordinary file opens. Doogle Pro never writes inside Brave's directory.

Bookmarks keep their folders and land in Doogle Pro's Chromium `Bookmarks` file. A URL that is already there is skipped. If Brave has more than one profile, choose one with `--brave-profile "Profile 1"` or the control center prompt.

Extensions are copied, read-only, from `Extensions\<id>\<version>\manifest.json`, including the manifest `key` so the extension id stays the same. Saved extension settings are copied too, and LevelDB `LOCK` files are skipped. Component extensions (Chromium locations 5 and 10) are skipped. Brave's originals are not modified.

```
DooglePro.exe --import-brave
DooglePro.exe --import-brave --brave-profile Default
```

## Extensions and uBlock Origin

**Install or update blocking** downloads `uBlock0_<version>.chromium.zip` from the official uBlock Origin GitHub release, checks its SHA-256 digest, and unpacks it. Doogle Pro loads that folder with `--load-extension` on the next start. That is the ad and tracker blocking setup. It does not come from the Chrome Web Store.

Ungoogled Chromium does not include Google's store button. For other extensions:

1. Open `chrome://extensions` and turn on Developer mode.
2. Download the Chromium Web Store helper from <https://github.com/NeverDecaf/chromium-web-store/releases>.
3. Drag the `.crx` onto the extensions page.
4. Install from the Chrome Web Store after that. That download contacts Google because you asked to install an extension. Doogle Pro does not send history, searches, or telemetry to Google.

## Data

| Path | Contents |
| --- | --- |
| `%APPDATA%\DooglePro` | Data when the exe is not portable |
| `<exe folder>\data` | Data when a `portable` file sits beside the exe |
| `engine\current` | Chromium that is running |
| `engine\previous` | Build kept for rollback |
| `engine\staging` | Verified update waiting for the next launch |
| `profile` | Chromium user data, bookmarks, cookies, downloads database |
| `themes` | The three theme packs |
| `extensions\ublock-origin` | Unpacked uBlock Origin |
| `policies\doogle-pro-policy.json` | Policy document |
| `settings.json` | SearXNG URL, theme, download folder, manifest URL |
| `diagnostics` | Feedback zips |

`DOOGLE_PRO_HOME` or `--data-dir` overrides the data root. A saved download folder is used only when that folder exists on this PC. Otherwise Doogle Pro uses this PC's Downloads folder, then `data\Downloads`.

## Build

Install stable Rust (1.88 or newer; that is what the current crates require) and run:

```
cargo test --workspace
cargo build --release -p doogle-pro
```

The release binary is `target\release\DooglePro.exe` on Windows. Package it with:

```
powershell -ExecutionPolicy Bypass -File scripts\package-windows.ps1
```

The script runs the tests, builds the release exe, and writes `dist\DooglePro-1.0.1-windows-x64.zip` plus its SHA-256. The zip is the launcher only. Chromium is downloaded on first launch.

From Linux, `cargo test --workspace` covers the updater, rollback, Brave import, search fallback, themes, and privacy flags. Launching the browser is Windows-only because the engine build is Windows x64. If the GNU Windows target is installed:

```
rustup target add x86_64-pc-windows-gnu
cargo build --release -p doogle-pro --target x86_64-pc-windows-gnu
```

The [Windows workflow](.github/workflows/windows.yml) runs the tests on Ubuntu and builds the portable zip on `windows-latest`.

## Limits

- The first launch needs a network path to GitHub and about 200 MB for the engine zip.
- Address-bar search works while the browser is open. The launcher runs in the background with no console window and exits when the browser process exits. A second launch opens another window. Startup notes are in `logs\launcher.log`.
- A theme, a download folder, hardware acceleration, and uBlock Origin apply when Chromium starts.
- Ungoogled Chromium does not randomize fingerprints the way Brave Shields does. The defaults above are the portable switches and policies that do not require Google or Microsoft services.
- Doogle Pro copies extension files and their saved settings out of the other browser. It does not modify that browser. Built-in browser passwords stay in the browser that created them.
- There is no Google account sync and no Microsoft WebView2 runtime to install.

## License

MIT. See [LICENSE](LICENSE). Ungoogled Chromium and uBlock Origin are downloaded at runtime and are not included in this repository. The mark in `assets/doogle.svg` is the Doogle logo.
