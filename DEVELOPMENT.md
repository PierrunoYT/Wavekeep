# Developing Wavekeep

Wavekeep uses Tauri v2 and Rust for the desktop backend, with a Svelte 5/SvelteKit
frontend in SPA mode. Server-side rendering is disabled in
`deezy/src/routes/+layout.ts`.

## Setup and commands

Install the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for
your platform, stable Rust, Bun, and Node.js with npm. From the repository root,
enter the application directory and install dependencies:

```bash
cd deezy
bun install --frozen-lockfile
bun run tauri dev
```

Run the remaining application commands from `deezy/`. The YouTube source runs
`yt-dlp` (which needs Deno for YouTube) and `ffmpeg` from the PATH; install them
to test it. Nothing else needs them.

In Amp orbs, `.agents/setup` installs the Linux packages, toolchains and locked
frontend dependencies, then fetches the locked Rust crates for the host.
The first Rust build or test run compiles them. `.agents/resume` only checks
that `bun`, `cargo` and `deezy/node_modules` are present.

The committed `bun.lock` defines frontend dependencies. Reinstall with
`--frozen-lockfile` after pulling dependency updates; stale `node_modules` can
otherwise make local checks use different versions. The `test` package script
uses Node's test runner even when invoked through Bun.

| Command | Purpose |
| --- | --- |
| `npm test` | Frontend regression tests |
| `npm run check` | Svelte/TypeScript diagnostics |
| `npm run build` | Production frontend build |
| `cargo test --manifest-path src-tauri/Cargo.toml` | Rust compilation and tests |
| `bun run tauri dev` | Vite server and native desktop window |
| `bun run tauri build` | Native production build and configured installers |

`npm run build` alone does not build a native installer.

## Module ownership

Paths below are relative to `deezy/`.

| Path | Responsibility |
| --- | --- |
| `src/routes/+layout.svelte` | Startup, theme/i18n initialization, progress events, history persistence, exit handling |
| `src/routes/+page.svelte` | Application shell and view selection |
| `src/lib/stores.ts` | Shared types and Svelte stores |
| `src/lib/downloadQueue.ts` | Queue, concurrency, cancellation, resume, and history clearing |
| `src/lib/downloadHistory.ts` | Recover interrupted history entries as paused |
| `src/lib/audioPlayer.ts` | Preview playback and playback-request lifetime |
| `src/lib/tray.ts` | Tray event listener and status subscriptions |
| `src/lib/components/search/` | Search and library (Loved Tracks, My Playlists) result rendering, types, and styles |
| `src-tauri/src/lib.rs` | Managed application state, command registration, window events |
| `src-tauri/src/commands/` | IPC handlers grouped by account, catalog, diagnostics (log), downloads, filesystem, history, settings, SoundCloud (search, links, Widevine device picker), Spotify, tag editor, themes, tray, and YouTube (`search_youtube_tracks`/`_artists`/`_playlists`, `get_youtube_track`, `get_youtube_album_tracks` for `uploads:<channel>` or `playlist:<id>`, `get_youtube_playlist_tracks`, `get_youtube_artist_albums`, `resolve_youtube_url`) |
| `src-tauri/src/deezer/` | Authentication, gateway and catalog requests, user library (Loved Tracks, profile playlists), media resolution, crypto, downloads, models, and the bandwidth limiter shared with Spotify, SoundCloud and YouTube |
| `src-tauri/src/spotify/` | OAuth/AP sessions, the Premium account check, Web API and Pathfinder search, AP catalog metadata, and librespot audio streaming |
| `src-tauri/src/soundcloud/` | Anonymous `api-v2` client (client_id lookup, search, catalog, link resolving) and HLS/progressive/DRM downloads |
| `src-tauri/src/youtube/` | yt-dlp backed source: link parsing and ID validation (`mod.rs`), search and catalog from yt-dlp JSON (`api.rs`), bounded cancellable child processes (`process.rs`: no console window, at most 8 at once, 120 s timeout, killed on cancel, URLs and search terms stripped from errors), and downloads (`download.rs`: 10 MiB range fetch from `*.googlevideo.com`, max 1 GiB → ffmpeg `-c:a copy` remux → tags → `.wavekeep.part` finalize). Track keys are `youtube:<11-char video id>` |
| `src-tauri/src/widevine.rs` | Widevine (L3) licence exchange and CENC decryption behind SoundCloud's DRM streams; needs a user-picked `.wvd` device |
| `src-tauri/src/audio.rs`, `tags.rs` | Helpers shared by the Spotify, SoundCloud and YouTube engines: capped body reads, cover fetch, progress events, `until_cancelled`, audio magic-byte check, lofty tagging |
| `src-tauri/src/paths.rs` | Provider-neutral destination paths and safe temp-file finalization shared by all four engines |
| `src-tauri/src/settings.rs` | Validated settings, credential storage, atomic private-file writes |
| `src-tauri/src/themes.rs` | Custom theme validation and persistence |
| `src-tauri/src/migration.rs` | One-time move of Deezy data and credentials to the Wavekeep identifier |
| `src-tauri/src/logging.rs` | Local diagnostic log: levels, redaction, rotation |
| `src-tauri/src/tray.rs` | System tray construction and menu updates |
| `src/lib/logger.ts` | Frontend logging and console/uncaught-error forwarding |
| `src/lib/notice.ts` | Startup-warning flag and Info & FAQ item ids |

`commands.rs` and `deezer/mod.rs` contain shared helpers and module exports;
handlers and client methods are split into their respective submodules.

## Download and persistence behavior

`DownloadQueueManager` owns the active count and limits concurrency to the
simultaneous downloads setting (1–10, default 3, read from the
`maxConcurrentDownloads` store on every pass, so changes apply right away). UI progress events update statuses without changing that count.
Notification delivery does not hold a download slot. When the pause-between-
downloads setting is set, starts are spaced at least that far apart (read from
the `downloadDelaySeconds` store); a skipped track releases its spacing.

The backend resolves metadata and media, streams/decrypts audio into a unique
`.wavekeep.part` file, and writes tags on a separate copy in the same folder.
If tagging fails, Wavekeep warns and saves the original untagged audio. Final
publication chooses a numbered name on collision, keeping the full filename
within 180 bytes. Filesystems without hard links must support an atomic rename
that refuses to overwrite an existing file. Otherwise publication fails rather
than risk replacing another file.

YouTube downloads follow the same flow with an extra step: yt-dlp only resolves
metadata and a direct HTTPS audio URL (WebM Opus, then M4A AAC, then MP3).
Wavekeep fetches the bytes itself from `*.googlevideo.com` in 10 MiB range
slices (YouTube throttles whole-file requests) through the shared speed limit,
capped at 1 GiB, then ffmpeg remuxes with `-c:a copy` (Opus → `.ogg`, AAC →
`.m4a`) before lofty tags and the `.wavekeep.part` publication.

With skip existing files enabled (the default), the backend first builds the
destination path and checks for a non-empty supported audio file. Deezer checks
`.mp3` and `.flac`; Spotify checks `.ogg`, `.flac`, `.mp3`, and `.m4a`;
SoundCloud checks `.m4a` and `.mp3`; YouTube checks `.ogg`, `.m4a`, and `.mp3`. A match
returns `status: "skipped"` without opening an audio stream. Only the current
folder structure is checked; the download folder is not scanned.

A download speed limit paces received bytes through one `BandwidthLimiter` in
`AppState`, so the limit applies to all concurrent downloads combined.

Pause requests cancel the transfer. Resume starts a fresh download, not a ranged
continuation. Completion is final once the file is published; later pause requests
must not remove or mark that file paused.

History snapshots normalize resolving, downloading, and tagging rows to paused
for recovery, without changing the live rows. When a snapshot exceeds 10 MiB,
older finished rows are omitted first, keeping resumable rows where possible.
Writes are debounced and serialized
in the frontend and use atomic file replacement in the backend. A normal exit
cancels active work and flushes pending history. A forced termination can lose
the most recent unsaved updates. Pending queue entries are not persisted.

Clearing history retains active and queued rows and never deletes audio files.
Deezer catalog list loaders follow pagination, validate API hosts, upgrade legacy
HTTP pagination links to HTTPS, and reject loops, exceeded limits, and failed
later pages rather than returning a silently incomplete list.

## Spotify catalog and authentication

Spotify separates catalog and download responsibilities:

- `api.rs` handles Web API search and user playlists. Track, album, and artist
  searches request up to ten results each and fall back to `pathfinder.rs` only after a Web API rate-limit error
  (Spotify currently answers that fallback with `403 Client/request not
  allowed`); playlist search remains on the Web API. Short 429 waits are retried at most
  twice, while `Retry-After` values over five seconds fail immediately.
- `ap.rs` resolves track, album, artist, playlist, Loved Tracks, and download
  metadata through the librespot AP session, with a Web API fallback for artist
  discographies when AP metadata is rejected or every album lookup fails. Track metadata uses eight concurrent
  requests while preserving result order. Artist discographies from the AP are capped at 120
  releases, silently; the Web API fallback pages up to 1,000. Unavailable individual tracks are skipped, but a completely failed
  track load returns an error.
- `download.rs` selects the best available audio format and streams through the
  AP session. The top-level `tags.rs` (shared with SoundCloud and YouTube) writes the OGG, FLAC, MP3, or M4A tags.

OAuth uses `http://127.0.0.1:5588/login`. The AP session (track metadata and
audio) always logs in with librespot's shared default Client ID, because Spotify
rejects AP metadata requests made under any other ID with a 400. The Web API
(search, playlists, library) uses the Client ID resolved from the saved
`spotify_client_id` setting, then `WAVEKEEP_SPOTIFY_CLIENT_ID` (or the older
`DEEZY_SPOTIFY_CLIENT_ID`), then the default;
with a custom ID this means a second browser login. Tokens are bound to the
Client ID that issued them, so changing the setting while connected logs out
both. The default token uses the `com.pierr.wavekeep` / `spotify_oauth`
credential-store entry and the custom-ID token uses `spotify_oauth_web`;
persistence is best-effort and a keyring failure requires a fresh login after
restart. Because both logins reuse the callback port, the success page carries
an empty favicon and the second login waits briefly and retries on a stray
request.

Wavekeep checks the account type with the AP login's own `GET /v1/me`
before every session opens. A custom login must identify the same account,
but need not report its type. For the AP login only `premium` passes,
a Free or Open account refuses with "Spotify Premium is required", and any
doubt (network error, rate limit, missing `product`) refuses too, keeping the
stored login. The account type and name shown in Settings come from that
answer. Available
quality depends on the formats Spotify lists for each track.

Logging goes through `src-tauri/src/logging.rs` (`logging::info("area", ...)`
and friends) and, from the UI, `src/lib/logger.ts`, which also forwards
`console.error`, `console.warn` and uncaught errors. Lines are written to
`wavekeep-debug.log` in the app log folder (`app_log_dir`, for example
`%LOCALAPPDATA%\com.pierr.wavekeep\logs`), rotated at 1 MB. The log is local
only: users copy, open or delete it from Info & FAQ for bug reports, and
nothing uploads it. Never log credentials, tokens, user names or search
queries, and wrap track names, artists and file paths in `logging::detail()`
so the **Track Details in Log** setting (`log_track_details`) can replace them
with `[hidden]`. Each line is also redacted (home folder as `~`, URL query
strings and long token-like strings removed). See "Logging (local only)" in
`AGENTS.md`.

## Implementation conventions

- Use Svelte 5 runes (`$state`, `$derived`, `$props`) for component reactivity.
- Dispose subscriptions/listeners even when registration finishes after unmount.
  Guard asynchronous results so older requests cannot replace newer selections.
- Register new Rust IPC handlers in `lib.rs`. Follow the existing command naming
  and camelCase frontend parameter conventions; return `Result<T, String>`.
- `get_settings` redacts the ARL. Keep credential persistence in Rust and preserve
  stored credentials during non-authentication settings updates. Credential-store
  fallback is shown explicitly in Settings; avoid logging credentials or gateway
  URLs containing session tokens.
- Use backend settings patches for individual preferences. Settings I/O and
  account replacement share the settings I/O lock.
- Keep the free-account MP3 128 quality override in both initial and retry paths.
- Expand folder-template placeholders once per template segment, then sanitize
  metadata. Metadata separators must not introduce additional directories.
- Add UI translation keys to all six files in `src/lib/i18n/locales/`.
- Check `src-tauri/tauri.conf.json` when introducing image or media origins;
  renderer resources are constrained by the Content Security Policy.

## Testing

Frontend tests live in `tests/*.test.mjs`. The helper transpiles TypeScript and
component script blocks, then supplies mocked stores, browser APIs, and IPC. The
tests cover state transitions and asynchronous races, not rendered Svelte DOM
behavior. Rust tests live beside the backend code under `#[cfg(test)]`.

The [September code review](deezy/CODE_REVIEW.md) records the validation as of
2026-09-10: 17 frontend tests, 15 Rust tests (the suites have grown since, and the
Spotify code postdates that review), clean Svelte diagnostics, and a production
frontend build. Live authenticated downloads, native notification prompts,
installer generation, and macOS/Linux runtime behavior were not exercised in
that review. Test these separately when changes affect those paths.
## Signed app updates

A normal source build supports manual version checks and the GitHub release page. To enable in-app installation, the **installed build** must already contain the release public key. Provide the same public key to all future releases; never commit a private key or password.

1. Once, from `deezy/`, use `npm run tauri -- signer generate -w <private-key-path>` with a path outside the checkout. Back up the key and password securely. Set `TAURI_SIGNING_PRIVATE_KEY` to that private path and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` in the release environment only.
2. Create a local Tauri configuration overlay containing `{"bundle":{"createUpdaterArtifacts":true},"plugins":{"updater":{"pubkey":"PUBLIC_KEY_CONTENTS"}}}`. Replace `PUBLIC_KEY_CONTENTS` with the complete contents of the generated `.pub` file, not a path. Build with `npm run tauri -- build --config <absolute-overlay-path>` in place of the ordinary build in step 6 below.
3. Attach the signed installer artifacts and a [Tauri v2 static manifest](https://v2.tauri.app/plugin/updater/#static-json-file) named `latest.json` to the **same** stable GitHub release. Use the exact release version, the matching platform keys, each asset's GitHub download URL and the contents of its `.sig` file. Match installer types to avoid switching between MSI and NSIS. Linux in-app updates require AppImage. Do not publish a partial release as latest.
4. Test **Settings → Check for updates** from the previous signed build. Check the download, signature verification and restart on each supported platform. The first upgrade from an unsigned build is manual.

## Release checklist

1. Pick the version number with the semantic-versioning rules in `AGENTS.md`
   (patch for fixes only, minor for any new feature). Update it together in `deezy/package.json`,
   `deezy/src-tauri/Cargo.toml`, and `deezy/src-tauri/tauri.conf.json`. The committed
   `bun.lock` does not contain the app version, so a bump alone needs no lockfile
   change (only a dependency change does). `deezy/src-tauri/Cargo.lock` is
   committed and does record the app version, so run a Rust build or test after
   the bump and commit the updated `Cargo.lock` with it.
2. Check dependencies: `bun audit` from `deezy/` and `cargo audit` from
   `deezy/src-tauri/` (see `AUDIT.md` for the advisories that are known and
   accepted, such as `rsa` in librespot, which has no fixed version).
3. Move the relevant `CHANGELOG.md` Unreleased entries into a dated version
   section. Keep source-only changes distinct from shipped installer behavior.
4. Install locked dependencies and run `npm test`, `npm run check`, `npm run build`,
   and `cargo test --manifest-path src-tauri/Cargo.toml`.
5. Smoke-test Deezer and Spotify login/session restoration (a Spotify Free
   account, when one is available, must be refused with "Spotify Premium is
   required" without closing the app), SoundCloud search and links (no login; one
   DRM track when a Widevine device is set), YouTube search, one link and one
   download (needs yt-dlp, Deno and ffmpeg on PATH), search and rate-limit
   fallback, catalog loading, previews where available, download/pause/resume,
   tagging, restart recovery, themes (a fresh profile starts dark), and tray
   shutdown on the release platform.
6. Build with `bun run tauri build` and verify the generated artifacts under
   `src-tauri/target/release/bundle/`.
7. Until Deezy installs are gone, the release notes must tell `.exe` users to
   start Wavekeep once before uninstalling Deezy, so `migration.rs` has moved their
   data and logins first. See `AGENTS.md` for how the migration works.
8. Make one release commit named `chore: prepare version X.Y.Z release` and an
   annotated tag `vX.Y.Z` with the message `Wavekeep vX.Y.Z`, then publish the
   appropriate installers and notes through the repository's release process.
   Push the commit and tag only when the maintainer asks, and never before the
   smoke test in step 5 has passed. Follow **Signed app updates** above for update-enabled releases.
