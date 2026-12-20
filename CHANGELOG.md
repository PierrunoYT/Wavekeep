# Changelog

All notable changes to Wavekeep (formerly Deezy) are documented here.

## [Unreleased]

### Changed

- Amp orbs now download Rust dependencies during setup and compile them on the first Rust build or test run.

## [0.5.1] - 2026-12-20

This release fixes downloads on macOS.

### Fixed

- **YouTube on macOS:** Find `yt-dlp`, `ffmpeg` and Deno installed with Homebrew, MacPorts, pipx or the Deno installer when Wavekeep is opened from Finder or the Dock.
- **Downloads to network shares and external drives on macOS:** Downloads no longer fail with "Operation not supported (os error 45)" and tags are written again on drives that support neither hard links, exclusive renames nor full flushes, such as SMB shares and exFAT drives ([#13](https://github.com/PierrunoYT/Wavekeep/issues/13)). Files that already exist are still never overwritten.

## [0.5.0] - 2026-12-17

This release adds manual update checks and fixes download reliability across all four sources, queue and history recovery, and file safety.

**Upgrading from Deezy on Windows?** If you use the `.exe` installer, start Wavekeep once before uninstalling Deezy so your settings, history and logins can migrate. The `.msi` upgrades Deezy in place.

### Added

- **Manual update checks** — Choose **Settings → Check for updates** to look for a newer stable release on GitHub. The published Windows installers open GitHub Releases for manual installation. They do not install updates in the app or check in the background.

### Dependency updates

- Updated SvelteKit, its static adapter, Vite and Rust dependencies before packaging. The release audits went from 25 findings to 7: four in SvelteKit and three in dependencies of `librespot-core`.

### Fixed

- **Download safety** — If tagging fails, Wavekeep saves the original audio instead of a partially rewritten file. Numbered filenames stay within the 180-byte limit. A download fails rather than risking an overwrite when the drive cannot safely publish a new file.
- **Cancellation and speed limits** — Cancel interrupts stalled Deezer and YouTube requests and cover downloads. Slow or shared speed limits no longer make healthy SoundCloud and YouTube streams time out after ten minutes.
- **Deezer** — Invalid track IDs and non-audio responses are rejected before they can count as successful downloads. Private playlists report the actual failure, and session retries stay with the original account.
- **Spotify** — Both browser logins must use the same account. Premium is checked with the playback login, even when the custom app omits the account type. Temporary refresh failures no longer clear the saved login, and errors clearing saved credentials are reported. Search requests up to ten results, artist albums have a fallback when all lookups fail, large libraries no longer silently stop at the old limits, and 256 kbps MP3 is no longer labelled AAC.
- **SoundCloud** — Adaptive playlists are no longer mistaken for MP3. Empty segments, missing media and unsupported byte ranges fail instead of saving broken audio. Sets retain repeated tracks, and pagination stops at the intended page.
- **YouTube** — Interrupted transfers no longer append a full response to an incomplete file or retry disk errors. Search counts characters rather than bytes, and hiding track details also hides paths in ffmpeg errors.
- **Large download histories** — Reaching the 10 MiB storage limit no longer blocks all future saves. Saved history keeps paused downloads and recent results first.
- **Closing with a hung window** — The backend's exit fallback now arms before the close event reaches the window, so a frozen WebView can no longer keep Wavekeep from exiting. Close to tray is ignored when the tray icon could not be created, since the window could never be reopened.
- **Tag Editor safety copy** — A failed write no longer discards a good safety copy: whether the file changed is decided by comparing its bytes, a copy that already exists is never deleted, and two edits at once are written one after the other. Saving no longer drops extra MP3 comments or additional FLAC values (such as several artists) of fields you did not change.
- **Settings** — The size limit is checked on the pretty-printed text that is actually written. A Deezer login that could only be saved in plain text is now marked as such, so an older keyring credential cannot replace it on the next start. The log setting for track details changes only after the save succeeded.
- **Migration** — Moving Deezy data across volumes copies to a temporary name first, so an interrupted copy is retried instead of counting as done.
- **Links and themes** — Spotify URIs with an ID that is not 22 characters and Deezer IDs over 20 digits are refused when pasted; malformed `rgb()`/`hsl()` theme colours such as `rgb(1,,2,3)` are rejected.
- **Download queue** — Dragging a queued track no longer brings back a download that has started or drops tracks queued since; a progress event that arrives after Pause no longer leaves the track stuck as active; Resume works while a cancellation is still finishing; history trimming keeps active, queued and paused downloads; a finished track can be downloaded again; the pause between downloads is counted from the real start; a failed history save is retried on the next change; the YouTube placeholder title no longer replaces the real one; a playlist with the same track twice no longer breaks the list.
- **Settings screen** — Privacy and behaviour switches go back when saving fails, saving without a Deezer login no longer reports a missing ARL, changing the Spotify Client ID also ends a login still being restored, older status timers no longer clear newer messages, and the history export's "Last month"/"Last year" filters are correct at the end of a month. The app no longer stays on the splash screen if the exit listener cannot be registered.
- **Translations** — The theme manager, keyboard shortcuts dialog, system notifications, tray tooltip and the tag warning are now translated in all six languages.

## [0.4.0] - 2026-11-23

### Added

- **SoundCloud source** — Search SoundCloud tracks, albums, artists and playlists, open an artist's uploads ("All tracks"), albums and playlists, and paste `soundcloud.com` track, set or profile links. No account is needed. Wavekeep downloads the best stream SoundCloud serves without encryption (today usually AAC 160 kbps, saved as `.m4a`; MP3 128 when that is better or the only option) and tags it with title, artist, release date, ISRC and artwork. Tracks that SoundCloud only offers as DRM-protected streams (many major-label releases) or as a 30-second preview are refused with a message saying so, unless a Widevine device is configured (see below). Downloads use the same queue, folder structure, skip-existing check and speed limit as the other sources.
- **SoundCloud DRM (Widevine)** — Choose a Widevine device file (`.wvd`) under **Settings → SoundCloud DRM** and Wavekeep also downloads the tracks SoundCloud only serves as Widevine-encrypted streams (`ctr-encrypted-hls`), which includes most major-label releases and is usually AAC 256 kbps. The licence request, the key unwrapping and the CENC decryption are implemented in Rust inside Wavekeep, so no external `mp4decrypt`/`shaka-packager` install is needed; the device file stays on the computer and is never uploaded. Only a file chosen through the picker is accepted, the content key is picked by its key ID, a pending licence request stops as soon as the download is cancelled, and a stream that has no segments or does not decrypt to audio fails instead of being saved. Wavekeep's own RSA operations use `rsa` 0.10, which has the constant-time fix for the Marvin attack. Without a device, and for FairPlay (`cbc-encrypted-hls`) streams, downloads still fail with the "DRM-protected stream" message. An unreadable or unapproved device file only switches DRM back off; it does not break plain SoundCloud downloads.
- **YouTube source** — Search YouTube videos, channels and playlists, open a channel's uploads ("All tracks") and playlists, and paste `youtube.com`, `music.youtube.com` or `youtu.be` video, playlist and channel links. No account is needed, but [yt-dlp](https://github.com/yt-dlp/yt-dlp), Deno (which yt-dlp needs for YouTube) and ffmpeg must be installed and on the PATH. yt-dlp only finds the videos and the audio address; Wavekeep downloads the audio itself in 10 MiB pieces through the shared speed limit, and ffmpeg repackages it without re-encoding: usually Opus as `.ogg`, otherwise AAC as `.m4a` (MP3 if that is all there is). Files are tagged with title, channel, upload date, the video thumbnail and the YouTube Music album (otherwise "YouTube"), and use the same queue, folder structure and skip-existing check as the other sources.

### Fixed

- **"NaN fans" on artist cards** — Artists with 1,000 or more fans showed "NaN fans" in search results in every language; they now show the short count, such as "2.2M fans".
- **Wavekeep closed right after the Spotify login with a Free account** — The Spotify library Wavekeep uses ends the whole program when it connects to a Spotify Free account, without any error or log line. Wavekeep now checks the account type right after the browser login (and on startup for a saved login) and refuses to connect with "Spotify Premium is required" instead; a saved Free-account login is removed. If the account type cannot be checked (network error or rate limit), Wavekeep does not connect either. The account type and name shown in Settings now come from Spotify's account data, so a Premium account is no longer sometimes shown as Free.

### Changed

- **Dark theme by default** — New installs now start in dark mode instead of following the OS color scheme. Light and System themes remain available in Settings.
- **Clearer risk warning** — The startup warning and the Info & FAQ now say plainly that Wavekeep is unofficial and used at your own risk, that Deezer and Spotify can warn, restrict, suspend or ban accounts that use download tools, and that the developer takes no responsibility for it. The warning appears once more for everyone, even if you ticked "Don't show this again" before. The `FAQ.md` file was rewritten to match, with a "Read this first" section at the top.

---

## [0.3.0] - 2026-10-24

### Added

- **Spotify source** — Wavekeep can now search Spotify and download from pasted Spotify track, album, artist, or playlist links. The encrypted audio stream is decrypted with the track's own key and written with metadata and cover art. At each bitrate OGG Vorbis is preferred over MP3; FLAC is only requested for Lossless, and if a track offers none of the usual formats, Wavekeep falls back in a fixed order (MP3 256, AAC 320 and 160, MP4 128, AAC 48 and 24, FLAC, then xHE-AAC) and refuses formats it cannot decrypt; a stream that does not decrypt to audio of the expected type fails instead of being saved. Connect once through a browser login; the credential is normally stored in the OS keyring, separate from the ARL. Access tokens refresh safely when several requests need one at once, and a stored token that Spotify rejects is refreshed once before asking for a new login.
- **Spotify quality** — Normal (96 kbps), High (160 kbps), Very high (320 kbps), or Lossless (FLAC, Premium). Wavekeep does not check the account type, so what a Free account can download depends on what Spotify serves.
- **Spotify catalog** — Direct track, album, artist and playlist lookups, download metadata, and Loved Tracks come from the librespot AP session rather than the rate-limited Web API; search, playlist search and your playlist list still use the Web API. Track lists load with bounded concurrency, unavailable individual tracks are skipped, a complete metadata failure is reported instead of appearing as an empty list, and artist discographies fall back to the Web API when the AP rejects the request.
- **Custom Spotify Client ID** — Settings accepts an optional Client ID from your own Spotify developer app, with the loopback redirect URI shown alongside it. The ID is used only for Web API requests (search and your playlist list) so they draw on your own quota; the AP session behind downloads always uses the default ID, because Spotify rejects AP metadata requests from other IDs, so connecting with a custom ID opens the browser login twice. Changing the ID disconnects the existing token so the next login uses the new app. The saved setting takes precedence over `WAVEKEEP_SPOTIFY_CLIENT_ID` (or the older `DEEZY_SPOTIFY_CLIENT_ID`).
- **Spotify rate-limit handling** — Web API 429 responses are retried at most twice and only for `Retry-After` waits of five seconds or less, avoiding long UI stalls. Track, album, and artist searches then try Spotify Pathfinder, and failures include the underlying error. As of 2026-10-23 Spotify answers Pathfinder with `403 Client/request not allowed`, so a custom Client ID is the reliable fix for a rate-limited default ID.
- **Tag editor for OGG and M4A** — The Tag Editor reads and writes OGG and M4A files, so Spotify downloads can be edited, and the Downloads view offers it for them.
- **Startup warning and Info & FAQ** — A warning about terms of service, account risk, credential safety and unofficial support appears when the app opens, with a "Don't show this again" option that is remembered per notice version. A new **Info & FAQ** button in the sidebar opens the same information plus a short FAQ (upgrading from Deezy, legality, bans, getting an ARL, quality limits, Spotify rate limits and double login, failed downloads, tags, privacy) in all six languages.
- **Local diagnostic log** — Wavekeep logs what it does to `wavekeep-debug.log` in its logs folder (`%LOCALAPPDATA%\com.pierr.wavekeep\logs` on Windows, `~/Library/Logs/com.pierr.wavekeep` on macOS, and `~/.local/share/com.pierr.wavekeep/logs` on Linux), which the system does not clean up on its own, with UTC times, levels and areas: startup, the move from Deezy, login results (account type only), quality fallbacks, the start and result of every download plus each Spotify download step, Spotify connect and rate limits, settings-storage warnings, panics, and frontend errors. It stays on the computer and Wavekeep never uploads it. Passwords, the ARL and login tokens are never written to it; on top of that, every line is cleaned before it is saved: the home folder appears as `~`, web addresses lose their query part (where tokens travel), and any long token-like string is replaced with `[redacted]`. **Info & FAQ** has **Copy recent log**, **Open log folder** and **Delete log** buttons (deleting asks for a second click) and a new "How do I report a problem?" entry. A new **Track Details in Log** setting (on by default) writes `[hidden]` instead of track names, artists and file paths when turned off. The file rotates to `wavekeep-debug.old.log` at 1 MB.
- **Clearer privacy information** — The in-app answer "What does Wavekeep collect or send?" and the FAQ now say exactly what is sent (only to Deezer and Spotify, nothing to the developer), what is stored on the computer, and how to remove each part. The System Tray setting is now translated too.

### Changed

- **Renamed to Wavekeep** — Deezy is now called Wavekeep, now that it downloads from Spotify as well as Deezer. The app identifier changed from `com.pierr.deezy` to `com.pierr.wavekeep`: on first start Wavekeep moves settings, download history, custom themes, and saved Deezer and Spotify logins over (old copies are removed only after the new ones check out), and MSI installs upgrade the existing Deezy install. New installs default to a `Music/Wavekeep` download folder; existing download folders are kept. `WAVEKEEP_NO_KEYRING` and `WAVEKEEP_SPOTIFY_CLIENT_ID` replace the `DEEZY_` variables, which still work. Unfinished downloads now use `.wavekeep.part`. The `.exe` installer installs Wavekeep next to Deezy instead of replacing it: start Wavekeep once before uninstalling Deezy, so the data has been moved first. After the move, the old Deezy app starts without settings or logins.
- **New logo and icons** — A white sound wave shaped like a "W" on a rounded purple square (in the app's accent colour) replaces the "D" logo in the app, the installers, and all platform icons. The tray shows the same icon on Windows and Linux, and the wave alone as a template image on macOS, which follows the menu-bar colours.
- **Deezer-free settings** — Saving settings no longer requires an ARL, so the Spotify source can be used without a Deezer account.

### Fixed

- **Tag Editor failures** — Saving tags now first copies the file next to itself (a hidden `.<name>.<hex>.wavekeep.bak` file) and puts the original bytes back if the write fails half way or a tag library hits an internal error, so a failed save such as a full disk normally leaves the song as it was. The copy is deleted afterwards. If Wavekeep itself is killed during a save, the file may be damaged and the copy stays next to it; if putting the original back fails, the error gives the copy's path. The file is still edited in place, so hard links, permissions and alternate data streams are kept.
- **Artist links** — Pasting an artist URL now asks for confirmation, showing the number of albums, before every track is added to the download queue. An artist without albums shows the usual message instead.
- **Spotify Liked Songs on large libraries** — Liked Songs used only the pages in the first reply from Spotify, so a large library could be cut short. The remaining pages are now followed (only `hm://` links, at most 200 extra pages and 10,000 tracks), and a page that cannot be read gives an error instead of a shorter list.
- **Untranslated texts** — The tray menu, the Deezer Free quality hint, and errors for pasted links now follow the selected language instead of always being English.
- **Minimize shortcut on macOS** — Wavekeep no longer registers its own Cmd+H there, which clashed with the system "Hide" shortcut; the system shortcut hides the app instead.
- **Download action buttons** — The retry and edit-tags buttons rendered as empty circles because the generic button padding squeezed the icon out.
- **Settings toggles** — The switches in Settings sit next to their labels again instead of the text hanging at the switch's baseline with no gap.
- **Download progress bar** — The bar now spans the whole row instead of stopping where the status text begins, which made it end at a different place on every row.
- **Hung downloads and an app that would not close** — An internal error during a download (for example a Deezer release date with accented characters, which crashed tagging) left the download hanging forever, kept its unfinished file, blocked that track from being retried, and stopped Wavekeep from closing. Downloads now end with an error and clean up (after a hard crash an unfinished `.wavekeep.part` file can remain, because there is no cleanup at startup), closing refuses new downloads and waits at most 30 seconds for the running ones, Wavekeep closes by itself if the window stops responding, and quitting from the macOS menu or Dock cleans up too.
- **Spotify login that never ends** — A browser login left open now times out after 5 minutes and frees its port, so **Connect** works again without restarting. A second Connect while one is waiting is refused, and connecting, restoring and disconnecting can no longer overlap (a disconnect during startup could be undone). Two small gaps remain: the login library discards the OAuth `state`, so another program on the same computer could answer the login with its own account, and a program holding an idle connection to port 5588 can keep it busy until it disconnects.
- **Long track names** — File and folder names are shortened to 180 bytes, always keeping the extension, so tracks with very long titles or artist lists can be downloaded. Names that already fit are unchanged.
- **Settings that could not be saved** — An out-of-range value in `settings.json` (for example after editing it by hand) blocked every later save; such values are now repaired on load and the repaired fields are logged.
- **Show in folder** — Folders with a comma in their name (such as `AC,DC`) open correctly.
- **Tag editor** — The "saved" message now appears, errors from the file and cover pickers are shown, and closing the editor while a file is loading no longer shows that file's tags the next time it opens.
- **Spotify Client ID** — An invalid Client ID is now reported in Settings instead of failing silently.
- **Smaller fixes** — Deezer sends a progress update per whole percent instead of every 2 KB, a cancelled download no longer slows the next one under a speed limit, a failed legacy-URL quality no longer stops the remaining qualities from being tried, and the tray tooltip can no longer overflow its Windows buffer.

### Security

These come from a full audit of the app (`AUDIT.md`).

- **Network paths** — On Windows, file paths sent by the interface are checked before any disk access, and network (`\\server\share`) paths are refused unless that share was chosen in a file dialog or holds the download folder. This stops a compromised page from making Windows send login hashes to another computer. Every refusal of the same kind (audio file, cover image, folder) now gives the same message, so it no longer reveals whether a file exists.
- **Narrower interface permissions** — The window may now only listen to events, hide itself and send notifications. Unused dialog, restart, tray and window permissions were removed, along with the unused `@tauri-apps/plugin-dialog` and `@tauri-apps/plugin-process` packages and the Rust process plugin.
- **Stricter content policy** — The CSP now also forbids plugins, frames, workers, `<base>` changes and form submissions; built-in prototypes are frozen; and the window can no longer navigate away from the app.
- **Validated input** — Deezer and Spotify IDs must be numeric or 22-character base62 before they reach an API address; theme colours must be plain colour values (a shared theme could cover the whole window); theme names refuse every Windows device name; the ARL may contain only letters and digits; and a Spotify Client ID must be 32 hex characters.
- **ARL only through login** — `save_settings` no longer accepts an ARL from the interface; only a verified login can change it. The ARL field turns off autofill and spell-check, and is emptied after a failed login.
- **Spotify network hardening** — Spotify requests are HTTPS-only with connect, read and total timeouts, responses and cover art are size-capped while they download, token refreshes time out, and the access token is never sent to a pagination link outside `api.spotify.com`.
- **Log integrity** — A single log call always writes one line (line breaks show as `⏎`), so text in a track title or error cannot fake extra log lines; web addresses lose their query in any letter case, including `ws://` and `wss://`; and a closed console no longer crashes logging. Pathfinder rejections and failures no longer put the server's response text in the log or in the error, because it could repeat what you searched for.
- **Other hardening** — A non-hex legacy CDN letter or a missing track ID now fails instead of building a wrong address or key, error messages no longer include download addresses, a stored Spotify expiry time can no longer crash startup, keyring access no longer blocks the app's worker threads, two downloads finishing under the same name on drives without hard links (macOS/Linux) can no longer overwrite each other (this code has not been compiled on those systems yet), CSV exports neutralise more spreadsheet formulas, and size limits are enforced while history and theme files are read.
- **Dependencies** — Vite 6.4.5, devalue 5.9.4 and source-map-js 1.2.2 fix known advisories in build tools, and the Rust crates h2, crossbeam-epoch, tokio, anyhow and event-listener were updated to fixed versions. `Cargo.lock` is now committed so every build uses the same versions. Known advisories that need a Tauri 2.12 or librespot upgrade (quick-xml, and `rsa`, which has no fix yet) are listed in `AUDIT.md`, which also notes that `cargo audit` still reports `rustls`, `rustls-webpki` and a few unmaintained crates that are not part of the Windows build.

---

## [0.2.25] - 2026-10-23

### Added

- **Loved Tracks and My Playlists** — Two new tabs next to Tracks, Albums, Artists, and Playlists list your Loved Tracks (with **Download All**) and the playlists on your profile. Private playlists can now be opened and downloaded, including from pasted links.
- **Simultaneous downloads** — A new setting chooses how many tracks download at the same time, from 1 to 10 (default 3). Changes apply to the running queue.

---

## [0.2.24] - 2026-10-19

### Added

- **Skip existing files** — Before downloading, Deezy checks whether an MP3 or FLAC file for the track already exists at its destination path. If it does, the track is skipped and shown as "Already downloaded", even after the download history was cleared. On by default; turn it off in Settings to always download. Files saved under a different folder structure are not detected.
- **Album track lists** — Clicking an album title in an artist's discography or in album search results opens its track list, like playlists, so individual tracks can be downloaded.
- **Pause between downloads** — A new setting spaces download starts 2–60 seconds apart. Skipped tracks don't trigger the pause.
- **Download speed limit** — A new setting caps the total speed of all downloads, with presets that match FLAC (1411 kbit/s) and MP3 320 (320 kbit/s) playback speed.

---

## [0.2.23] - 2026-10-07

### Fixed

- **MP3 tag safety** — The tag editor no longer treats an unreadable ID3 tag as empty. Opening such a file shows the read error instead of blank fields, and saving refuses rather than replacing the tag, so existing frames and cover art are never wiped.
- **Settings with an unavailable keyring** — On Linux without a running or unlocked Secret Service, a failed credential read no longer blocks login and every settings change; saving continues to the private-file fallback. A failed save no longer deletes a stored credential that could not be read.
- **Search download state** — Track rows in search results now show download progress and completion.
- **Tag editor** — Clearing a field removes it from the file instead of restoring the old value, and a total track or disc count without a number no longer writes track 1. Saving a FLAC keeps a full `DATE` such as `2023-05-01` when the year is unchanged. Change File no longer reverts to the original file, and releasing a text selection over the backdrop no longer closes the editor.
- **Queue reordering** — Dragging a queued track by its grip now reorders the queue.
- **Settings before first login** — Theme, language, notification, search-history, and tray preferences are saved before an account is connected instead of reverting on restart.
- **Settings save keeps the session** — Saving settings while logged in no longer re-authenticates unless a new ARL is entered, and a failed login or rejected setting no longer marks a working session as logged out. The download folder is now chosen with Browse only.
- **History during downloads** — Download history is saved at most two seconds after a change, even while downloads are running.
- **Single instance** — Launching Deezy again focuses the running window instead of starting a second copy that could overwrite newer settings.
- **Custom export range** — Custom date ranges in history export use local days, so the last day is no longer dropped west of UTC.
- **Download errors** — Error messages in history, tooltips, and notifications no longer include CDN URLs.
- **Download finalization** — On volumes without hard-link support, completed downloads are moved into place atomically instead of copied, so an interruption can't leave a truncated file under the final name.
- **Search API errors** — Legacy search and catalog errors show Deezer's message instead of "Unknown error".
- **Credential store** — A plaintext ARL saved with `DEEZY_NO_KEYRING` replaces the older keyring entry on the next normal launch instead of being discarded. A failed directory sync after settings were written no longer reports the save as failed.
- **Theme names** — Names with `:` or other characters Windows reserves are rejected instead of being saved to an alternate data stream or another drive.
- **Cover art** — The tag editor shows and replaces the front cover even when another picture precedes it.
- **History limit** — The oldest history rows are dropped at 10,000 entries instead of every later save being rejected.
- **Show in folder** — Network folders open correctly on Windows, and failures are shown instead of being silent.
- **Queue removal** — Removing a resumed or retried track from the queue returns it to paused instead of leaving it stuck at 0%.
- **Keyboard shortcuts** — Global shortcuts are ignored while a dialog is open, so Escape no longer clears the search behind it, and Space activates a focused button instead of toggling playback.
- **Tray tooltip** — Paused queued tracks are no longer counted as in progress.
- **Mini player** — At 1024 px or narrower, the last list row is no longer hidden behind the player.
- **Stale search errors** — Album and playlist download errors no longer appear over a newer search.
- **Custom theme state** — Choosing a built-in theme clears the custom theme, so its card no longer shows "Active".
- **ARL draft** — A typed ARL is kept when leaving and returning to Settings.
- **Translations** — Added the missing search-history error message to all locales.

---

## [0.2.22] - 2026-09-10

### Changed

- **New Deezy identity** — Introduced a violet SVG D monogram with a download-arrow cutout and a monochrome variant. Updated the sidebar, splash-screen asset, favicon, tray icon, and bundled platform icons to use the new logo.

### Fixed

- **Preview playback** — Obsolete playback failures no longer stop a newer preview. Invalid seek and volume values are ignored, and stopping unloads the media source.
- **Theme switching** — Built-in themes clear custom color overrides, stale custom-theme loads cannot replace a newer selection, and custom theme changes apply after successful persistence.
- **Download state and history** — Late cancellation responses cannot overwrite completion. Clearing history retains active and queued rows; saved interrupted transfers recover as paused. History writes now use atomic replacement.
- **Download slots** — Notification permission and delivery no longer hold a completed download's queue slot.
- **Complete catalog loading** — Album tracks, artist albums, and playlist tracks follow API pagination, with errors for failed later pages, repeated pages, or exceeded limits.
- **Search details** — Old artist and playlist responses cannot replace a newer selection, and superseded search debounce timers are canceled.
- **Filenames and metadata** — Custom templates keep metadata separators and placeholder-like text literal. Unicode release dates, Windows device names, control characters, and overflowing numeric tags are handled safely.
- **Session and HTTP handling** — Stale automatic login cannot replace a newer account; HTTP error bodies are rejected; redirect chains are limited; gateway request URLs are omitted from error messages.
- **Subscription cleanup** — Settings and layout initialization clean up after unmounting, and concurrent or interrupted tray initialization no longer leaves duplicate listeners.
- **Quality labels** — Added requested-quality and quality-label translations across the supported locales.

### Added

- **Frontend regression tests** — `npm test` runs focused playback, download state, history recovery, theme, search, and lifecycle tests with mocked browser and IPC dependencies.
- **Backend regression coverage** — Added tests for catalog pagination, HTTP error handling, and filename/metadata edge cases.
- **Development guide** — Documented setup, module ownership, persistence, validation, and release steps in `DEVELOPMENT.md`.

---

## [0.2.21] - 2026-08-20

### Changed

- **Dependency security updates** — Updated the Svelte, SvelteKit, Vite, Tauri, and supporting frontend packages, with secure overrides for vulnerable transitive dependencies. `bun audit` now reports no known frontend vulnerabilities.

### Security

- **Restricted local-file access** — Renderer requests can read or edit only audio and cover files approved through Deezy's native pickers or located in the configured download folder. File-reveal and output-folder operations use the same trusted-path checks.
- **Validated remote resources** — Backend requests and redirects are limited to HTTPS Deezer and Deezer CDN hosts, preventing untrusted media or API URLs from reaching internal or unrelated services.
- **Resource limits** — Added size and entry limits for remote API/media responses, editable audio and cover files, settings, custom themes, and download history to prevent excessive memory or disk use.

### Chores

- **Amp orb lifecycle** — Added executable `.agents/setup` and `.agents/resume` scripts that provision Tauri system libraries, Bun, Rust, frontend packages, and Cargo dependencies in a fresh Amp orb.

---

## [0.2.20] - 2026-08-07

### Added

- **Optional credential-store fallback** — Deezy can store the ARL in `settings.json` when the OS credential store is unavailable or disabled with `DEEZY_NO_KEYRING`, and clearly warns when plaintext storage is active. On Unix, the fallback file is restricted to owner-only permissions.

### Fixed

- **Download response validation** — Downloads now reject unsuccessful HTTP responses, empty streams, and responses over the safety limit instead of publishing corrupt error bodies as completed audio.
- **Safe download shutdown** — Exiting Deezy now cancels active work, waits for temporary-file and copy-fallback cleanup, and prevents partial output from being left under a completed filename during a normal quit.
- **Queue pause and duplicate handling** — Paused queued tracks remain available to resume, the tray Resume action stays enabled, and tracks cannot be queued again while resolving or writing tags.
- **Atomic settings updates** — Renderer settings changes now patch backend state under one lock, preserving search history and preventing stale theme, locale, notification, and download-setting snapshots from overwriting newer changes.
- **Tag warning visibility** — Metadata-writing failures are captured by the always-mounted application layout and remain visible on completed downloads.
- **Cover-art memory limits** — The tag editor accepts only valid JPEG or PNG replacement artwork up to 20 MiB and avoids base64-expanding oversized embedded covers.
- **Disabled notification races** — Turning notifications off now clears pending notifications and prevents in-flight permission checks or queued deliveries from showing notifications after they have been disabled.

### Security

- **Private fallback credentials** — Settings files containing a plaintext ARL reject symlinks and are not used on Unix unless owner-only permissions can be established and verified.
- **Validated credential replacement** — A replacement ARL is authenticated before it is persisted; failed keyring or settings writes preserve or restore the previous credential instead of silently destroying a working login.
- **Keyring-first persistence** — Successful credential-store saves write only redacted settings to disk, and existing keyring credentials remain authoritative over stale plaintext after an interrupted operation.
- **Session refresh isolation** — A download refreshing an older session can no longer replace a newer authenticated client.

---

## [0.2.19] - 2026-07-14

### Fixed

- **Concurrent download file collisions** – Downloads now reserve temporary and final filenames atomically, preventing simultaneous tracks with the same destination name from overwriting or interfering with each other.
- **Cross-filesystem finalization** – Added a no-clobber copy fallback for filesystems that do not support hard links, including cleanup of incomplete destination files when finalization fails.
- **Download activity tracking** – Kept the queue manager authoritative for active download counts so progress events cannot introduce incorrect or negative counts.
- **Cancellation cleanup** – Download cancellation registrations are now removed on every completion path, and duplicate active track IDs are rejected safely.
- **Shutdown history persistence** – Pending debounced download-history updates are flushed before the application exits, including tray-initiated exits.
- **Number input CSS warning** – Added the standard `appearance` property alongside `-moz-appearance` in the tag editor.

### Changed

- **Async runtime responsiveness** – Moved blocking file writing, metadata tagging, settings, history, theme, and credential-store operations away from Tokio worker threads where appropriate.
- **Frontend IPC typing** – Replaced remaining untyped settings and tray payloads with shared TypeScript interfaces, including settings updates, folder structures, and tray state.
- **Focused module structure** – Split the large command handler, Deezer client, and search view files into smaller modules organized by responsibility without changing their public behavior.

---

## [0.2.18] - 2026-06-24

### Added

- **Custom folder templates** – Added a custom folder structure option with placeholders for artist, album, title, track number, disc number, release date, and release year.
- **Release checklist** – Added manual release documentation covering version bumps, verification, installer builds, tags, and GitHub release uploads.

---

## [0.2.17] - 2026-05-05

### Added

- **Auto-updater** – Built-in update checker in Settings powered by `tauri-plugin-updater`. Shows available version and release notes, downloads and installs with a progress bar, then relaunches automatically.

### Changed

- **README** – Rewritten to be user-focused; technical and developer documentation moved to a separate local file.

---

## [0.2.16] - 2026-05-03

### Added

- **Tag Editor for local MP3/FLAC files** – New `TagEditorModal` lets you edit metadata (title, artist, album, album artist, year, track/disc numbers, genre, label, comment) and album cover art on any local MP3 or FLAC file. Backed by new Tauri commands (`pick_audio_file`, `pick_cover_image`, `read_image_as_data_url`, `read_file_tags`, `write_file_tags`) using `id3` for MP3 and `metaflac` for FLAC.
- **Sidebar entry** – New "Tag Editor" button in the sidebar opens the editor with no file pre-selected.
- **Edit Tags from Downloads** – Completed `.mp3`/`.flac` rows in `DownloadsView` now show an "Edit tags" pencil button that opens the editor pre-populated with the downloaded file path.
- **Cover preview for newly-picked artwork** – Picking a replacement cover image now reads it through the backend and renders an immediate preview (with a "NEW COVER SELECTED" badge) before saving.
- **Localization** – `nav.tagEditor`, `downloads.actions.editTags`, and the full `tagEditor.*` block translated for English, German, Spanish, French, Italian, and Portuguese.

### Fixed

- **`pt.json` structural bug** – The `tagEditor` block was nested inside `notifications` and a duplicate `notifications` object was appended, silently dropping all tag-editor strings at runtime. Restored to a single top-level `tagEditor` block plus single `notifications`.

## [0.2.15] - 2026-04-19

### Fixed

- **True pause/cancel semantics for downloads** – Pausing a download now triggers real backend cancellation instead of UI-only state changes, and resume only requeues work that was genuinely canceled.
- **Partial-file cleanup and duplicate churn** – Downloads now write to an in-progress temp file and only finalize to the target filename on successful completion; temp/partial files are cleaned up on failure or cancellation.
- **Backend request lock contention** – Search and metadata command handlers no longer hold the shared client mutex across awaited network calls, reducing unnecessary request serialization and latency spikes.
- **Deezer URL validation hardening** – URL parsing now validates scheme/host/path shape explicitly, and frontend URL handling relies on backend canonical validation messages.
- **Tray listener lifecycle leak** – Tray manager now keeps and disposes all store subscription unsubscribers during destroy, preventing duplicate updates after re-initialization.
- **Out-of-order search result races** – Search UI now uses a request-token guard so stale responses cannot overwrite newer query results.

## [0.2.14] - 2026-03-15

### Fixed

- **ARL input persistence across view switches** – Fixed `SettingsView.svelte` losing pasted ARL text when navigating away to Search/Downloads before saving. Added a `settingsArlDraft` Svelte store so unsaved ARL input is preserved while navigating between views, and the draft is cleared automatically after a successful login/save.
- **SvelteKit tsconfig warning during build** – Fixed "Cannot find base config file ./.svelte-kit/tsconfig.json" warning by running `svelte-kit sync` before `vite build`, ensuring the `.svelte-kit` folder exists before TypeScript/Vite reads the config.

### Documentation

- **README** – Added Deezer URL input feature, updated logo path (SVG), Tech Stack (Vite 6), Usage steps for URL paste, and project structure (parse_deezer_url).
- **FAQ** – Corrected app data paths to `com.pierr.deezy` (Windows/macOS/Linux), added Deezer URL paste FAQ and troubleshooting for "Track not found" on URLs.

## [0.2.13] - 2026-03-14

### Fixed

- **Track URL direct download lookup** – Fixed valid Deezer track URLs showing "Track not found" in the new URL download input. Track handling now uses a dedicated backend `get_track_by_id` command (via `/track/{id}`) instead of relying on `search_tracks("id:...")`, which could fail for valid IDs.
- **URL download reliability for track links** – Registered the new command in Tauri invoke handler and updated `SearchView.svelte` URL parsing flow to fetch and queue the exact track by ID.
- **Windows "Show in folder" behavior** – Fixed clicking downloaded track titles opening Documents instead of the song directory. `show_in_folder` now resolves the absolute file path and opens the parent folder directly in Explorer, with safe handling for directory inputs and extended `\\?\` paths.

## [0.2.12] - 2026-03-14

### Added

- **Deezer URL download input** – Added a new URL input section in `SearchView.svelte` that accepts Deezer track, album, artist, and playlist links and routes them through a new backend `parse_deezer_url` command for direct download/queue actions.

### Fixed

- **Frontend type-check regressions** – Resolved TypeScript/Svelte errors introduced during URL parsing integration by aligning quality types with `QualityOption`, typing download progress status as `DownloadStatus`, and fixing invalid `onMount(async () => cleanup)` patterns in `SettingsView.svelte` and `+layout.svelte`.
- **Sidebar view callback typing** – Updated `+page.svelte` view switching to accept string input from `Sidebar` with a `ViewType` type guard, preventing callback signature mismatch while keeping runtime safety.

## [0.2.11] - 2026-03-07

### Fixed

- **Active download count going negative** – Fixed a bug in `downloadQueue.ts` where the active download counter could decrement below zero. When a download was paused mid-flight (after `incrementActiveCount` had been called), early-return paths inside the `try`/`catch` blocks did not account for the `finally` block also calling `decrementActiveCount`, resulting in a double-decrement. Added a `didIncrement` flag so `finally` only decrements when the increment actually ran.
- **Rate limiter race condition with concurrent downloads** – Fixed `RateLimiter.throttle()` in `rateLimiter.ts` where multiple concurrent callers could all read the same `lastCallTime` simultaneously, all conclude no wait was needed, and bypass the rate limit entirely. Calls are now serialized through an internal promise chain so each caller waits its own minimum interval in sequence.
- **Multiple queue-processing loops racing** – Fixed `downloadQueue.ts` where the `finally` block called `processQueue()` unconditionally, allowing multiple concurrent `downloadTrack` completions to each start a new processing loop. The call is now guarded with `!this.processing` so only one loop runs at a time.
- **`blocking_lock()` in async context** – Fixed `lib.rs` window close handler using `state.settings.blocking_lock()` inside a Tokio async runtime, which can deadlock if the lock is held by an async task on the same thread. Replaced with `try_lock()`, falling back to allowing the close if the lock is contended.
- **Duplicate tag-writing error paths** – Consolidated the MP3/FLAC tag-writing error handling in `download.rs` from two identical copy-pasted `if let Err` blocks into a single unified handler, eliminating the duplication.
- **Album track fetch performance** – `get_album_tracks` in `mod.rs` previously fetched tracks then waited for that to complete before fetching album metadata (cover art, title) in a second sequential HTTP round-trip. Both requests are now issued concurrently with `tokio::try_join!`.

## [0.2.10] - 2026-03-05

### Added

- **Example themes** – Added 8 new example themes to the collection: Purple Haze (vibrant purple), Ocean Teal (tropical teal), Crimson Red (bold red), Golden Amber (luxurious gold), Rose Pink (soft pink), Slate Gray (professional gray), Cherry Blossom (delicate pink), and Cyber Neon (futuristic cyan). Total of 11 example themes now available for import

### Improved

- **Theme Manager UI** – Theme cards now always display description, author, and color palette preview instead of only showing on hover; all theme details are loaded upfront for better browsing experience
- **Theme creation backend** – Updated `create_example_themes` command to include all 11 themes (previously only created 3 of the 11 available themes)

### Fixed

- **AES padding panic** – Fixed a runtime panic in `encrypt_download_url` (`crypto.rs`) that occurred for tracks whose combined URL data exceeded 80 bytes (e.g. track IDs with 10+ digits). The previous code padded to a fixed minimum of 80 chars, leaving the byte array length potentially not a multiple of 16; the AES encryption loop then called `GenericArray::clone_from_slice` on a short trailing chunk and panicked. The buffer is now padded to the next multiple of 16 (AES block size) regardless of input length
- **Windows file reveal** – Fixed `show_in_folder` on Windows passing `/select,` and the file path as two separate arguments to `explorer.exe`. Explorer requires them as a single combined token (`/select,<path>`); splitting them caused the file to not be highlighted (or the wrong location to open). The argument is now formatted as one string
- **System theme listener leak** – Fixed a memory/listener leak in `+layout.svelte` where the OS `prefers-color-scheme` change listener was never removed on cleanup. `removeEventListener` was called with a freshly created anonymous function that had never been registered; the actual handler is now stored as a variable and reused in both `addEventListener` and `removeEventListener`
- **Space shortcut fires in textarea** – Fixed keyboard shortcut handler in `keyboardShortcuts.ts` ignoring Space in `INPUT` fields but not in `TEXTAREA` or `contentEditable` elements. Typing a space in a textarea would incorrectly trigger the play-pause shortcut. All keys except `Escape` are now fully blocked while any text-input element is focused
- **Dead `BATCH_NOTIFICATION_THRESHOLD` constant** – `notifications.ts` defined `BATCH_NOTIFICATION_THRESHOLD = 2` but `flushPendingNotifications` hard-coded `=== 1` directly, making the constant a no-op. The condition now uses the constant so the batching threshold is controlled from one place
- **Notification drop below batch threshold** – Fixed `flushPendingNotifications` only sending the first notification when below the batch threshold, silently dropping the rest. All pending notifications below the threshold are now sent individually
- **Theme Manager accessibility** – Fixed Svelte a11y warning "noninteractive element cannot have nonnegative tabIndex value" by removing unnecessary `tabindex`, `role`, and `aria-label` from theme card container; interactive buttons inside cards remain properly accessible
- **Theme Manager reset** – Fixed "previewTheme is not defined" error when clicking "Reset to Default Theme" button; removed reference to deleted `previewTheme` variable after refactoring to use `themeDetails` Map
- **User profile image** – Fixed profile image not loading when user has no custom avatar on Deezer; now properly displays fallback avatar icon instead of attempting to load broken CDN URL with all-zero hash

### Chores

- Removed `TASKS.md` from version control and added it to `.gitignore`

## [0.2.9] - 2026-02-28

### Removed

- **Lyrics feature** – Removed lyrics viewer functionality due to poor availability from Deezer API (most tracks return "no lyrics available"). Removed `LyricsModal.svelte` component, lyrics button from track listings, `get_track_lyrics` backend command, and all related translations

### Documentation

- **README**: Added account blocking risk warning — users have reported account suspensions when using similar tools
- **README**: Added Discord server badge and link (`https://discord.gg/dvuWBeXSf3`)
- **README**: Added links to FAQ, Changelog, and LICENSE in a new "Additional Resources" section
- **FAQ.md**: Added new FAQ document covering security, downloads, setup, troubleshooting, and legal questions

## [0.2.8] - 2026-02-26

### Fixed

- **Production CSP blocking covers & audio** – Album cover images and audio preview playback worked in `tauri dev` but failed in the installed exe; the Content Security Policy was missing `media-src` for Deezer CDN audio URLs (`https://*.dzcdn.net`) and `img-src` was listing specific subdomains instead of the wildcard — CSP is now fully permissive for all `*.dzcdn.net` resources

## [0.2.7] - 2026-02-26

### Fixed

- **+page.svelte**: Fixed missing closing `</script>` tag that caused `element_unclosed` error preventing the app from loading; script tag was accidentally left open after refactoring
- **+page.svelte**: Removed redundant `role="main"` from `<main>` element (semantic HTML already implies the role)

### Improved

- **Component architecture**: Refactored all 10 Svelte components with improved code quality, type safety, and accessibility
  - Enhanced reactivity patterns using modern Svelte 5 `$effect` and `$state` runes
  - Added comprehensive TypeScript type annotations for all functions and parameters
  - Improved accessibility with proper ARIA labels, roles, and semantic HTML
  - Optimized event handlers and reduced code duplication
  - Better error handling and validation throughout
  - Enhanced performance with optimized state management and computed values
- **i18n utilities**: Refactored internationalization modules with improved type safety and functionality
  - Added comprehensive input validation for all formatter functions (handles invalid/infinite values)
  - Enhanced locale detection with fallback handling and normalization (strips region codes)
  - Added new utility functions: `isLocaleSupported`, `getSupportedLocaleOrDefault`, `changeLocale`
  - Improved error handling for invalid dates and numeric values
  - Added `formatTime` and `formatFileSize` formatters for better data presentation
  - Better code organization with constants (`DEFAULT_LOCALE`, `MILLION`, `THOUSAND`) and helper functions
  - Enhanced type definitions with `LocaleInfo` interface and readonly arrays
- **Core library modules**: Refactored all 7 core TypeScript modules with comprehensive improvements
  - **audioPlayer.ts**: Enhanced type safety, added helper methods (`getVolume`, `getDuration`, `getCurrentTime`), improved event handler management, better error handling with clamping functions
  - **downloadQueue.ts**: Optimized queue processing with helper functions, improved state management, better type safety with `DownloadStatus` type, enhanced error handling and validation
  - **keyboardShortcuts.ts**: Improved shortcut matching logic, added utility methods (`has`, `getShortcut`, `clear`), enhanced key formatting with arrow keys support, better input element detection
  - **notifications.ts**: Added notification batching with configurable limits, improved permission handling, better error truncation, added utility methods (`clearPending`, `getPendingCount`)
  - **rateLimiter.ts**: Enhanced with utility methods (`reset`, `canCallNow`, `getCallCount`), added input validation, better timing accuracy, improved documentation
  - **stores.ts**: Added comprehensive type definitions (`DownloadStatus`, `QualityOption`), exported constants (`DEFAULT_VOLUME`, `DEFAULT_THEME`), explicit `Writable` types for all stores
  - **tray.ts**: Added debounced updates to reduce API calls, improved cleanup with `destroy()` method, better tooltip building logic, enhanced type safety
- **Route and app files**: Refactored core SvelteKit routes and configuration files
  - **+layout.svelte**: Extracted helper functions for initialization, theme management, and event handling; improved code organization with constants; better cleanup with `onDestroy`; optimized theme application with separated logic
  - **+page.svelte**: Centralized keyboard shortcut registration, added type safety with `ViewType`, improved cleanup with `onDestroy`, better code organization with helper functions
  - **app.css**: Added CSS custom properties for transitions and shadows, enhanced with utility animations (`fadeIn`, `slideUp`), improved global styles with better resets, added selection styling
  - **app.html**: Enhanced meta tags (description, theme-color, color-scheme), improved accessibility with viewport-fit and role attributes, better SEO with descriptive title

### Fixed

- **DownloadsView**: Fixed `ReferenceError: unsubHistory is not defined` caused by invalid reactive statement that tried to reference `unsubHistory` before initialization; moved store subscription into `onMount` lifecycle function for proper initialization and cleanup
- **Navigation**: Fixed sidebar navigation buttons (Search, Settings) not switching views — problematic `$effect` block with store subscriptions was interfering with reactivity; moved subscriptions to `onMount` to restore proper view switching
- **SettingsView**: Fixed confusing empty ARL input field when already logged in — added visual indicator showing "ARL token is securely saved (hidden for security)" with updated placeholder text to clarify that the field is for updating the token

## [0.2.6] – 2026-02-24

### Fixed

- **DownloadsView**: Fixed invalid Svelte 5 prop syntax `{history=downloadItems}` → `history={downloadItems}` and replaced Svelte 4 `on:close` event directive with Svelte 5 `onClose` callback prop for `ExportHistoryModal`, which previously caused the modal close callback to never fire
- **SettingsView**: Fixed double-toggle bug on all three toggle switches (Notifications, Search History, System Tray) — `bind:checked` and the wrapper `onclick` were both mutating state on a single user click, causing the value to flip twice (no visible change); save functions no longer re-toggle state, label clicks stop propagation, and store subscriptions created in `onMount` are now properly unsubscribed on unmount
- **Sidebar**: Fixed user avatar fallback icon never being visible when `user.image` is falsy — `.avatar-fallback` CSS sets `display: none` by default (correct for image-error fallback) but the `{:else}` branch fallback was never overridden to `display: flex`
- **QueueView**: Fixed `dragDisabled` never being reset to `true` after a completed drag-and-drop reorder, leaving the entire queue draggable from any point rather than only from the drag handle
- **SearchView**: Fixed missing `clearTimeout(searchTimeout)` in `onMount` cleanup, which could trigger `doSearch()` after the component was unmounted
- **ExportHistoryModal**: Fixed `handleOverlayKeydown` closing the modal when Enter is pressed inside the date inputs — added `event.target !== event.currentTarget` guard so only keypresses directly on the overlay backdrop are handled
- **Rate limiter timing**: Fixed timing drift in rate limiter where `lastCallTime` was updated after the wait period, causing slight cumulative delays over many calls; now updates timestamp correctly based on whether throttling occurred
- **Keyboard shortcuts**: Simplified and fixed modifier key matching logic to require exact matches — shortcuts now properly distinguish between plain keys and modified keys (e.g., 'K' vs 'Ctrl+K')
- **Tray pause/resume**: Fixed tray pause/resume toggle only pausing queued downloads but not actively downloading tracks; added tracking of active download IDs so all downloads (active and queued) can be paused from the system tray

### Security

- **Settings hint XSS hardening** – Removed raw HTML rendering from the ARL hint in Settings (`{@html}` replaced with text interpolation) and updated locale strings to plain text
- **Null-byte filename sanitization** – Strips `\0` from generated filename/path components to prevent OS-level truncation issues
- **Cover-art memory guardrail** – Enforces a 10 MiB size cap for album-cover downloads to reduce memory-exhaustion risk from abnormal responses
- **Search history input cap** – Rejects oversized search-history entries (>500 bytes) to prevent unbounded settings-file growth

## [0.2.5] – 2026-02-22

### Added

- **New app logo and icons** – Replaced branding with the new `logodeezy.svg` design and regenerated Tauri icon assets (`.ico`, `.icns`, and PNG/Appx sizes) for desktop packaging
- **Startup splash screen** – Added branded startup screen with app logo and loading spinner, shown for a minimum duration before the app renders

### Fixed

- **Rust build warning cleanup** – Removed an unused trailing `downloaded` assignment in `download.rs` to eliminate `unused_assignments` warning during `tauri dev/build`
- **Startup transition polish** – Main UI now fades in smoothly after splash completion for cleaner app boot experience

## [0.2.4] – 2026-02-22

### Added

- **Languages** – Added Portuguese and Italian translations
- **Open downloaded songs from history** – Added clickable track titles in Downloads history that reveal the downloaded file in the OS file manager (Explorer/Finder/Linux file manager)

### Fixed

- **Downloads header actions styling** – Scoped status-row icon button styles to prevent them from overriding top-right header actions, fixing merged/stacked labels where `Export History`, `Clear history`, and `History` could render incorrectly
- **Windows file reveal from history** – Fixed `show_in_folder` Explorer invocation to use a Windows-safe absolute path and `explorer /select,` argument handling (including `\\?\` prefix cleanup), so clicking a downloaded track reveals the correct file instead of opening Documents
- **Free-account quality reporting** – Enforced effective quality selection in backend download command so free accounts request `MP3_128`; download history now avoids misleading `Requested MP3 320 -> Downloaded MP3 128` entries

### Documentation

- **README accuracy** – Updated Usage to include the Playlists tab and clarified settings persistence (non-secret settings in JSON, ARL in OS credential store)

## [0.2.3] – 2026-02-22

### Security

- **Credential fail-closed behavior** – `Settings::save` now requires successful OS credential-store writes and never falls back to persisting ARL in plaintext JSON
- **Renderer token exposure removed** – `get_settings` now redacts ARL before returning to the renderer process; new backend `auto_login` command handles session restore without exposing raw tokens
- **Crash hardening in crypto path** – Replaced panic-prone `expect` and unchecked slicing in download URL/decryption code with fallible error handling
- **Network/stream guardrails** – Added client connect/read timeouts and a 1 GiB per-track download safety cap to reduce hang/DoS risk
- **Safer export path handling** – Removed `unwrap()` when resolving save dialog paths during history export

### Fixed

- **MP4_RA3 file extension** – Fixed `get_quality_ext` returning `.mp3` for `MP4_RA3` quality; it now correctly returns `.mp4`, preventing ID3 tag writes to MP4 files
- **Missing Sunset Orange example theme** – `create_example_themes` now creates all three built-in themes (Sunset Orange, Forest Green, Midnight Blue) to match the example-themes directory and README
- **Dead code in download buffer handling** – Removed unreachable `buffer.len() == 2048` condition in the trailing-bytes section of `download_track`; the while-loop above guarantees `buffer.len() < 2048` at that point, so the decryption branch could never execute. Trailing partial chunks are correctly written as-is per Deezer's encryption scheme

### Documentation

- **README intro** – Corrected "SvelteKit 5" to "SvelteKit 2 + Svelte 5" in the introductory paragraph to match the actual dependency versions (`@sveltejs/kit ^2.9.0` + `svelte ^5.0.0`) and the Tech Stack table

## [0.2.2] – 2026-02-21

### Removed

- **Auto-update system** – Removed built-in auto-updater (Tauri updater plugin, update check on startup, update modal, "Check for Updates" button in Settings). Signing keys and signature generation are no longer required for builds

### Fixed

- **Download queue race condition** – Fixed race condition in queue processing that could cause downloads to stall when new items are added during processor flag transition. Added concurrency control to prevent multiple queue processors from running simultaneously
- **Keyboard shortcut logic** – Fixed inverted modifier key matching logic that prevented shortcuts without modifiers from working when any modifier key was pressed. Separated required and unwanted modifier checks for accurate shortcut detection
- **Audio player memory leak** – Added `destroy()` method to audio player manager with proper event listener cleanup. Event handlers are now stored as references and removed on cleanup to prevent memory leaks
- **Download decryption corruption** – Fixed critical bug where remaining buffer bytes after chunk processing were written without decryption check, potentially leaving encrypted data in downloaded files. Added proper decryption logic for partial chunks based on Deezer's encryption scheme
- **Download progress accuracy** – Fixed progress calculation that always incremented by 2048 bytes even when chunks were smaller, causing incorrect progress reporting. Now tracks actual chunk sizes for accurate download progress
- **Artist album track counts** – Hide "0 tracks" display when Deezer API doesn't provide track count data for artist discography albums
- **Settings accessibility** – Added ARIA roles and keyboard event handlers to toggle wrappers for notifications, search history, and system tray settings to resolve Svelte a11y warnings
- **Update checker** – Fixed "could not fetch a valid release json" error by updating release script to generate `latest.json` file with proper signature and metadata for Tauri updater plugin

## [0.2.1] – 2026-02-21

### Added

- **Playlist search & download** – New "Playlists" tab in search view to find and browse playlists, view tracks, and batch-download all tracks with one click

### Changed

- Resolve all Clippy warnings: remove needless borrow in `commands.rs`, use `.is_multiple_of()` in `download.rs`, derive `Default` for `FolderStructure` in `settings.rs`

### Fixed

- **i18n translation loading** – Fixed race condition where translation keys (e.g. `search.tabs.playlists`) were displayed as raw text instead of translated strings. Now properly awaits locale initialization using `waitLocale()` before rendering UI
- **Settings toggle buttons** – Fixed corrupted toggle switches for notifications, search history, and system tray where the purple circle overlapped text and buttons were non-functional. Restructured toggle component with separate wrapper for proper layout and click handling

## [0.2.0] – 2026-02-21

### Security

- Move ARL token storage from plaintext JSON to OS credential store (Windows Credential Manager / macOS Keychain / Linux Secret Service) with automatic migration
- Obfuscate Blowfish and AES cryptographic keys at rest in the binary (XOR deobfuscation at runtime)
- Generate real Ed25519/minisign updater signing keypair (replaces placeholder public key)
- Sanitize lyrics HTML output to prevent XSS injection from Deezer API data
- Add path traversal protection to theme load/save/delete operations (`sanitize_theme_name`)
- Restrict settings file permissions to `0600` on Unix to protect stored ARL token
- Disable `withGlobalTauri` to prevent exposing Tauri IPC on `window.__TAURI__`
- Remove all verbose `eprintln!` debug logging that could leak sensitive settings, user IDs, or session details
- Add CSV formula injection protection to download history export (`sanitize_csv_field`)
- Enforce minimum TLS 1.2 and HTTPS-only on the HTTP client
- Remove overly broad `process:default` Tauri capability, scope to `process:allow-restart` only

## [0.1.0] – 2026-02-21

Initial release of Deezy — a modern desktop Deezer downloader built with Tauri 2, SvelteKit 2, Svelte 5, and Rust.

### Added

#### Core Features

- **Track search** – Search for tracks, albums, and artists via Deezer public API with debounced input and rate limiting
- **Track download** – Download tracks with Blowfish CBC decryption and automatic quality fallback (FLAC → MP3 320 → MP3 128)
- **Album browsing & download** – Browse album tracklists and batch-download all tracks with one click
- **Artist discovery** – Artist search results in a responsive card grid with photo, album count, and fan count; click to view full discography
- **Playlist search & browsing** – Find and browse playlists, view tracks, and batch-download
- **Audio preview** – 30-second preview playback with mini player, seek bar, volume control, and Space bar shortcut

#### File Management

- **ID3v2.4 tagging** – Automatic MP3 metadata: title, artist, album, album artist, year, track/disc number, genre, label, and 1000×1000 cover art
- **FLAC tagging** – Vorbis comments and embedded cover art
- **Folder structure options** – Configurable download organization (Flat, Artist/Track, Artist/Album/Track, Album/Track)
- **Export history** – Export download history as CSV or JSON with file picker

#### Download Queue

- **Concurrent downloads** – Up to 3 simultaneous downloads with priority sorting
- **Real-time progress** – Live progress bars via Tauri events
- **Drag-and-drop reordering** – Reorder pending downloads with visual feedback and drag handles
- **Pause/resume** – Pause active downloads and resume later with high priority
- **Retry failed downloads** – One-click retry on errored items
- **Persistent history** – Download history saved to disk and restored on app restart
- **System notifications** – Toast notifications for completed and failed downloads

#### User Interface

- **Sidebar navigation** – Search, Downloads, and Settings views with active download badge
- **User profile** – Avatar and name displayed in sidebar after login
- **Theme system** – Light, Dark, and System themes with instant switching and OS theme detection
- **Custom themes** – Import/export custom theme files with JSON-based color definitions and theme manager
- **Keyboard shortcuts** – Ctrl+F for search, Ctrl+1/2/3 for navigation, Escape to clear, Shift+? for help
- **Internationalization** – Full i18n support with English, Spanish, French, and German translations
- **System tray** – Tray icon with menu, minimize to tray, download status, and Ctrl+H shortcut

#### Settings & Security

- **ARL authentication** – Login with Deezer ARL token (show/hide toggle)
- **Auto-login** – Automatic session reconnect on app start
- **Download folder picker** – Choose where downloads are saved
- **Quality selector** – MP3 128 / MP3 320 / FLAC with Free account detection
- **Settings persistence** – Configuration saved as JSON in app data directory
- **Search history** – Recent searches dropdown with click-to-search and privacy toggle

#### Backend & Technical

- **Rust backend** – Deezer API client with ARL-based authentication and CSRF auto-refresh
- **Rate limiting** – Separate limiters for search (2 req/s) and download (3 req/s) operations
- **Quality fallback transparency** – Download history displays requested vs actual quality when fallback occurs
- **Non-blocking tag errors** – Warnings emitted to frontend when tag writing fails without blocking downloads
