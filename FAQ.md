# Wavekeep FAQ

This FAQ describes Wavekeep 0.4.0. Use the headings to jump to what you need.

---

## Read this first

**Wavekeep is an unofficial tool.** It is not made, approved or supported by Deezer, Spotify, SoundCloud or YouTube.

- **It can get your account banned.** Downloading with software like this breaks Deezer's and Spotify's terms of service. They can warn, restrict, suspend or ban an account, and they can do it without notice. Spacing out downloads (see [Can I slow downloads down?](#can-i-slow-downloads-down)) makes the activity look more like normal listening, but it does not remove the risk.
- **You use it at your own risk.** Wavekeep comes with no warranty. The developer takes no responsibility for banned or restricted accounts, lost playlists, subscriptions or purchases, or anything else that happens because you used it. Do not use an account you cannot afford to lose.
- **Copyright is your responsibility.** Only download music you have the right to copy. See [Is Wavekeep legal to use?](#is-wavekeep-legal-to-use)

If you do not accept this, do not use Wavekeep.

---

## 🚀 Getting started

### What is Wavekeep?

A desktop app (Windows installers are published; macOS and Linux can be built from source) that searches Deezer, Spotify, SoundCloud and YouTube and downloads tracks, albums and playlists with tags and cover art. It was called Deezy before version 0.3.0.

### How do I get my Deezer ARL token?

1. Log into [deezer.com](https://www.deezer.com) in your browser.
2. Open DevTools (`F12`) and select **Application** in Chromium-based browsers or **Storage** in Firefox.
3. Open **Cookies** → `https://www.deezer.com`.
4. Copy the complete value of the `arl` cookie.
5. Paste it into Wavekeep's Settings and click **Save & Login**.

Treat the ARL like a password. Do not share it, post it in screenshots, or include it in bug reports.

### Can I use Spotify without Deezer?

Yes. Connect Spotify in Settings (a browser login on Spotify's own page), then choose Spotify as the music source. You do not need a Deezer account or ARL. You can also paste a full `open.spotify.com` track, album, artist or playlist link, or a `spotify:` URI, into the music URL field.

### Do I need an account for SoundCloud?

No. Choose SoundCloud as the music source in Search, or paste a `soundcloud.com` link. Wavekeep uses the same anonymous access as the soundcloud.com web player. Many major-label releases are only offered as Widevine-encrypted streams: choose a Widevine device file (`.wvd`) under **Settings → SoundCloud DRM** to download them, otherwise Wavekeep says they cannot be downloaded. Tracks that only have a 30-second preview (Go+ or region-restricted) are refused with a message too.

### Do I need an account for YouTube?

No, but you need three free tools installed and on your PATH: yt-dlp, Deno (yt-dlp needs a JavaScript runtime for YouTube) and ffmpeg. Restart Wavekeep after installing them. Without yt-dlp Wavekeep says "YouTube needs yt-dlp on PATH. Install yt-dlp and ffmpeg, then restart Wavekeep" (the same with ffmpeg when only that is missing). There is no setting. If YouTube searches or downloads stop working, update yt-dlp first; YouTube changes often.

### Does Spotify work with a Free account?

No, the Spotify source needs **Spotify Premium**. The library Wavekeep uses to talk to Spotify (librespot) closes the whole program as soon as it connects to a Free account, and nothing appears in the log. In 0.3.0 Wavekeep therefore just closed right after the Spotify login. Since 0.4.0 it checks your account type first, at login and each time it restores your saved login at startup, and shows "Spotify Premium is required" instead; a saved Free login is then removed. Deleting saved credentials or app data does not help; only a Premium account does. Deezer still works with a Free account.

### Can I paste a link to download?

Yes. The **music URL** field in Search accepts `deezer.com`, `open.spotify.com`, `soundcloud.com`, `youtube.com` and `youtu.be` links:

- Track links add one track.
- Album and playlist links add all their tracks.
- Artist links add the tracks of every album returned for that artist, after asking you to confirm the number of albums. SoundCloud profile links add the user's uploads (up to 500) after asking you to confirm the number of tracks.
- YouTube: video links (`watch?v=`, `youtu.be/<id>`, `/shorts/`, `/embed/`, `/live/`) add one track; playlist links (`/playlist?list=`, or `/watch?list=` without `v=`) add the playlist; channel links (`@handle`, `/channel/UC…`, `/c/<name>`, `/user/<name>`) add the channel's uploads (up to 1000) after asking you to confirm. `www.`, `m.` and `music.youtube.com` work too. A link with both `v=` and `list=` adds only the video.

Deezer links must be full `http(s)://` links with a numeric ID, such as `https://www.deezer.com/track/123456`, optionally with a locale like `/en/`. Short links and other domains are not supported.

---

## 🎵 Downloads & quality

### What quality can I download in?

- **Deezer**: Free MP3 128; Premium MP3 128/320 or FLAC.
- **Spotify** (Premium only): 96, 160, 320 kbps (default) or Lossless (FLAC), OGG preferred.
- **SoundCloud**: best stream, usually AAC 160 (AAC 256 with a Widevine device).
- **YouTube**: best audio (Opus, AAC or MP3), not re-encoded.

### Why did I get a lower quality?

Not every track has every quality. Deezer falls back FLAC → MP3 320 → MP3 128; Spotify takes the closest format. Downloads show the actual quality.

### Where are my downloads saved?

In the folder set in Settings (default: `Music/Wavekeep`), as Flat, Artist/Track, Artist/Album/Track, Album/Track or a [custom template](README.md#custom-folder-templates).

### Can I download albums, playlists or Loved Tracks?

Yes: **Download All**, or click a title to pick tracks. Deezer and Spotify also have **Loved Tracks** and **My Playlists**; on SoundCloud and YouTube use an artist's **All tracks**. Up to 10 downloads at once (default 3).

### Will it download a track I already have?

Not with **Skip Existing Files** on, as long as the folder structure is unchanged. Otherwise a numbered copy is saved.

### Can I slow downloads down?

Yes: **Pause Between Downloads** (2–60 s) and **Download Speed Limit** in Settings. This does not prevent bans.

### Does Resume continue where it stopped?

No, the track starts again.

### Does clearing history delete my music?

No, only the history entries.

---

## 🔒 Privacy & security

### Can my account get banned?

Yes. See [Read this first](#read-this-first). Wavekeep never asks for your Deezer or Spotify password, but your ARL is a session credential: protect it like a password.

### What does Wavekeep collect or send?

**Nothing goes to the developer.** There are no analytics, telemetry, crash reports or Wavekeep servers. Wavekeep contacts GitHub for updates only when you request it in Settings. Wavekeep talks to Deezer, Spotify, SoundCloud and YouTube (and their image and audio servers) to log in, search, preview and download; with a Widevine device chosen, SoundCloud DRM tracks also need a licence request to SoundCloud's licence server. Your Spotify login happens in your browser on Spotify's own page. For YouTube, Wavekeep runs the yt-dlp and ffmpeg programs installed on your computer: yt-dlp looks up YouTube (with its own config files ignored and its self-update turned off), and ffmpeg only repackages the downloaded file.

| Stored on your computer | Where | How to remove it |
|---|---|---|
| Settings, incl. your last 20 searches and the path of your Widevine device file | `settings.json` in the app-data folder | Clear or turn off search history in Settings; **Remove** the device under SoundCloud DRM |
| Download history | `download_history.json` | Clear it in Downloads |
| Custom themes | `themes/` | Delete them in Settings |
| Deezer ARL and Spotify logins | OS credential store (the ARL goes into `settings.json` only if that store is unavailable) | Log out or disconnect in Settings |
| Diagnostic log | `wavekeep-debug.log` in the logs folder | **Delete log** in Info & FAQ |
| Your music | Your download folder | Delete the files yourself; clearing history never touches them |

### How are my logins stored?

- **Deezer ARL:** in the OS credential store (Windows Credential Manager, macOS Keychain, Linux Secret Service). If that is unavailable and nothing is stored yet, it falls back to `settings.json` and moves into the credential store once it works. `WAVEKEEP_NO_KEYRING=1` forces the file. The window never gets the ARL back, a new ARL is checked with Deezer before it replaces the old one, and it is only sent to Deezer over HTTPS.
- **Spotify:** a browser login, not your password. The tokens go to the credential store, separately from the ARL; without it you log in again after a restart. **Disconnect** in Settings removes them.

### Does Wavekeep keep a log? What is in it?

Yes, a diagnostic log that never leaves your computer unless you share it. It is in `%LOCALAPPDATA%\com.pierr.wavekeep\logs` (Windows), `~/Library/Logs/com.pierr.wavekeep` (macOS) or `~/.local/share/com.pierr.wavekeep/logs` (Linux).

- **Records:** start and version, the move from Deezy, login results (account type only), quality fallbacks, each download's start and result, Spotify rate limits and errors, with track IDs.
- **Track names, artists and file paths** are included unless you turn off **Track Details in Log** in Settings; then they read `[hidden]`.
- **Never:** passwords, your ARL, login tokens or your searches. Your home folder shows as `~`, web addresses lose their query part, and long token-like strings become `[redacted]`.
- **Size:** at 1 MB it rotates to `wavekeep-debug.old.log`. **Delete log** in Info & FAQ removes both files.

### What local files can Wavekeep access?

Only the audio files and cover images you pick in its own file dialogs, the Widevine device file you choose under **SoundCloud DRM**, plus audio files in your download folder. The Tag Editor keeps a hidden `.wavekeep.bak` copy while saving and restores the file if the save fails. Settings, history and themes live in the app-data folder.

---

## 🛠️ Troubleshooting

### Downloads are stalling or not starting.

- **Deezer:** save a current ARL; try MP3 128.
- **Spotify:** reconnect in Settings.
- **SoundCloud:** DRM-only tracks need a Widevine device (Settings → SoundCloud DRM).
- **YouTube:** update yt-dlp; yt-dlp, Deno and ffmpeg must be on PATH.
- Retry, or quit from the tray and restart. Leftover `.wavekeep.part` files after a crash can be deleted.

### My ARL expired or stopped working.

Copy the current `arl` cookie from deezer.com and save it in Settings.

### Spotify search is rate-limited, or my Client ID does not work.

The default Client ID is shared and often rate-limited. Create a Spotify developer app with redirect URI `http://127.0.0.1:5588/login`, paste its Client ID in Settings, then approve **both** browser logins.

### A link, album or playlist does not load.

Use a full `https://` link from deezer.com, open.spotify.com, soundcloud.com, youtube.com or youtu.be (no `on.soundcloud.com`). Check region and connection, update your ARL or yt-dlp.

### Covers, previews or a source do not load.

Update Wavekeep and make sure your firewall, DNS filter or proxy allows Deezer, Spotify, SoundCloud and YouTube (incl. `*.dzcdn.net`, `*.scdn.co`, `*.sndcdn.com`, `*.googlevideo.com`).

### The app shows a blank or black screen.

Quit from the tray and reopen, or reinstall. Last resort: rename the `com.pierr.wavekeep` app-data folder (resets settings, history and themes; logins stay).

### How do I report a problem?

Info & FAQ → **Copy recent log**, then paste it with a short description in a [GitHub issue](https://github.com/PierrunoYT/Wavekeep/issues) or on [Discord](https://discord.gg/dvuWBeXSf3). The log has no passwords or tokens; turn off **Track Details in Log** to hide track names.

---

## 🔄 Updates & moving from Deezy

### How do I update Wavekeep?

Choose **Settings → Check for updates**. Wavekeep only checks GitHub when you ask. If **Download update** appears, download the package and wait for signature verification. Save any changes and finish or remove active and queued downloads, then choose **Install and restart**. Wavekeep saves download history before installing.

If your build or platform does not support in-app updates, open [GitHub Releases](https://github.com/PierrunoYT/Wavekeep/releases/latest), download the installer matching your installation, quit Wavekeep from the tray and run the installer. Back up important files first. Updater signatures are separate from Windows code signing, so SmartScreen may still warn.

Prebuilt macOS and Linux packages are not published. If you built from source:

```bash
cd Wavekeep
git pull
cd deezy
bun install --frozen-lockfile
bun run tauri build
```

Then install the bundle from `src-tauri/target/release/bundle/`. See the [development guide](DEVELOPMENT.md).

### I used Deezy. Will I lose my data when I install Wavekeep?

No. Wavekeep is Deezy's new name. The first time it starts, it moves your settings, download history and custom themes from Deezy's data folder into its own, and moves your saved Deezer ARL and Spotify login to Wavekeep's entries in the credential store. Your download folder setting and your music files are not touched.

With the `.exe` installer, Deezy stays installed next to Wavekeep. **Start Wavekeep once before you uninstall Deezy.** If you uninstall Deezy first and tick **"Delete the application data"**, its uninstaller deletes the data before Wavekeep can move it. The `.msi` installer upgrades Deezy in place, so this does not come up.

### What exactly does the move from Deezy do?

Every Tauri app has an internal identifier that decides where it keeps its data and how its credential-store entries are named. Deezy's was `com.pierr.deezy`; Wavekeep's is `com.pierr.wavekeep`. On every start, before anything is loaded, Wavekeep:

- **Moves your data:** `settings.json`, `download_history.json` and the `themes` folder go from the old folder to the new one (on Windows from `%APPDATA%\com.pierr.deezy` to `%APPDATA%\com.pierr.wavekeep`). Anything already in the new folder is kept and never overwritten. The old folder is removed only once it is empty.
- **Moves your logins:** each saved credential (Deezer ARL, Spotify tokens) is copied to the new name and read back to check it, and only then is the old entry deleted, so a secret is never lost. If Wavekeep already has a newer login, the old one is just removed. If an old entry cannot be removed, it stays and the log says so. With `WAVEKEEP_NO_KEYRING` set, the ARL is in `settings.json` and moves with it.

Once everything has moved these steps do nothing. What happened is in Wavekeep's log; see [Does Wavekeep keep a log?](#does-wavekeep-keep-a-log-what-is-in-it).

Good to know:

- After the move, the old Deezy app starts with default settings and no saved logins.
- On macOS, the Keychain may ask once whether Wavekeep may read the logins Deezy saved.
- On Windows, Deezy's browser cache in `%LOCALAPPDATA%\com.pierr.deezy` is not moved; you can delete that folder.
- On Linux, the old `~/.local/share/com.pierr.deezy` folder keeps Deezy's browser data, so it is not removed automatically; you can delete it.
- The startup warning appears once more, because that choice was stored with the browser data.
- The older `DEEZY_NO_KEYRING` and `DEEZY_SPOTIFY_CLIENT_ID` environment variables still work next to the `WAVEKEEP_` ones.

---

## ⚖️ Legal

### Is Wavekeep legal to use?

Wavekeep is provided for educational and personal use, but that does not make every use lawful. Downloading or extracting music can violate [Deezer's](https://www.deezer.com/legal/cgu), [Spotify's](https://www.spotify.com/legal/end-user-agreement/), [SoundCloud's](https://soundcloud.com/pages/terms) or [YouTube's](https://www.youtube.com/t/terms) terms of service, copyright law, or all of them. A subscription does not give you permission to copy or share recordings.

Laws differ by country. You alone are responsible for finding out whether your use is allowed and for getting any permission you need. This FAQ is not legal advice. Do not redistribute downloaded music or use it commercially without the rights holders' permission.

### Does Wavekeep support the artists?

No. Downloading through Wavekeep does not pay artists or other rights holders. Support them through authorised streams, purchases, merchandise or live shows.

---

## 💬 Community & support

Question not answered here? Join the [Discord server](https://discord.gg/dvuWBeXSf3) or open an [issue on GitHub](https://github.com/PierrunoYT/Wavekeep/issues). Remember: Wavekeep is unofficial, comes without warranty, and is used at your own risk.
