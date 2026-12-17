use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use serde_json::Value;
use tauri::Emitter;
use tokio::io::{AsyncWrite, AsyncWriteExt};
use url::Url;

use super::api;
use super::bare_track_id;
use crate::deezer::bandwidth::BandwidthLimiter;
use crate::deezer::models::DownloadResult;
use crate::paths::{
    build_download_path, cleanup_temp_file_async, create_temp_download_file,
    finalize_download_file, find_existing_download, TrackPathMeta,
};
use crate::settings::FolderStructure;
use crate::audio::{emit_progress, fetch_cover, looks_like, until_cancelled};
use crate::tags::{self, TrackTags};
use crate::widevine;

/// Shown as the requested quality: SoundCloud has no quality setting, the
/// best stream is always taken.
const REQUESTED_QUALITY: &str = "SOUNDCLOUD";
/// Formats that count as "already downloaded" at the destination.
const AUDIO_EXTENSIONS: [&str; 2] = [".m4a", ".mp3"];
const MAX_PLAYLIST_BYTES: usize = 2 * 1024 * 1024;
const MAX_AUDIO_BYTES: u64 = 1024 * 1024 * 1024;
/// One HLS segment, decrypted in memory before it is written.
const MAX_PART_BYTES: u64 = 64 * 1024 * 1024;
/// A Widevine licence is a few kilobytes; anything far larger is not one.
const MAX_LICENSE_BYTES: usize = 1024 * 1024;
const API_PREFIX: &str = "https://api-v2.soundcloud.com/";
/// SoundCloud's Widevine licence server, reached with the `licenseAuthToken`
/// that comes back with the encrypted transcoding URL.
const LICENSE_URL: &str = "https://license.media-streaming.soundcloud.cloud/playback/widevine";

const DRM_MESSAGE: &str = "SoundCloud only offers this track as a DRM-protected stream; choose a Widevine device (.wvd) in Settings to download it";
const PREVIEW_MESSAGE: &str =
    "SoundCloud only offers a 30-second preview of this track (SoundCloud Go+ or region-restricted)";

#[derive(Debug, Clone, PartialEq)]
struct Choice {
    url: String,
    progressive: bool,
    ext: &'static str,
    label: String,
    /// `ctr-encrypted-hls`: needs a Widevine CDM and CENC decryption.
    drm: bool,
}

/// An HLS media playlist: the init section followed by every segment, plus the
/// Widevine PSSH when the stream is DRM-protected.
#[derive(Debug, Clone, PartialEq)]
struct Hls {
    parts: Vec<Url>,
    pssh: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub async fn download_track(
    track_key: &str,
    output_dir: &str,
    folder_structure: &FolderStructure,
    custom_folder_template: &str,
    skip_existing: bool,
    bandwidth: &BandwidthLimiter,
    speed_limit_kbps: u32,
    cdm_path: Option<&Path>,
    app: &tauri::AppHandle,
    cancel_flag: Arc<AtomicBool>,
) -> Result<DownloadResult, String> {
    crate::logging::info("soundcloud", format!("download start: {}", track_key));
    let Some(metadata) = until_cancelled(api::track(bare_track_id(track_key)), &cancel_flag).await else {
        return Ok(result(String::new(), REQUESTED_QUALITY, "canceled"));
    };
    let (track, raw) = metadata.map_err(|e| {
        crate::logging::warn("soundcloud", format!("track metadata failed: {}", e));
        e
    })?;
    crate::logging::debug(
        "soundcloud",
        format!("track metadata ok: {}", crate::logging::detail(format!("{} - {}", track.artist, track.title))),
    );
    emit_progress(app, track_key, &track.title, 0.0, "resolving");

    let choice = select_transcoding(&raw, cdm_path.is_some()).map_err(|e| {
        crate::logging::warn("soundcloud", format!("no usable stream: {}", e));
        e
    })?;
    crate::logging::debug(
        "soundcloud",
        format!(
            "selected {} ({}, {}{})",
            choice.label,
            choice.ext,
            if choice.progressive { "progressive" } else { "hls" },
            if choice.drm { ", DRM" } else { "" }
        ),
    );

    let path_meta = TrackPathMeta {
        artist: track.artist.clone(),
        album: if track.album.is_empty() { "Unknown".to_string() } else { track.album.clone() },
        title: track.title.clone(),
        track_number: None,
        disc_number: None,
        release_date: track.release_date.clone(),
    };

    if skip_existing {
        if let Some(existing) = find_existing_download(
            output_dir,
            folder_structure,
            custom_folder_template,
            &path_meta,
            &AUDIO_EXTENSIONS,
        )
        .await?
        {
            emit_progress(app, track_key, &track.title, 100.0, "complete");
            return Ok(result(existing.to_string_lossy().to_string(), &choice.label, "skipped"));
        }
    }

    let authorization = raw["track_authorization"].as_str().unwrap_or_default();
    let Some(stream) = until_cancelled(stream_url(&choice.url, authorization), &cancel_flag).await else {
        return Ok(result(String::new(), &choice.label, "canceled"));
    };
    let (stream_url, license_token) = stream?;
    let http = api::http()?;
    let (parts, pssh) = if choice.progressive {
        (vec![stream_url], None)
    } else {
        let Some(playlist) = until_cancelled(fetch_text(&http, &stream_url), &cancel_flag).await else {
            return Ok(result(String::new(), &choice.label, "canceled"));
        };
        let hls = parse_hls(&stream_url, &playlist?)?;
        (hls.parts, hls.pssh)
    };
    if !choice.drm && pssh.is_some() {
        // The transcoding looked plain but SoundCloud encrypted the playlist.
        return Err(DRM_MESSAGE.to_string());
    }
    if choice.drm && pssh.is_none() {
        return Err("SoundCloud did not send the Widevine data for this track".to_string());
    }
    crate::logging::debug("soundcloud", format!("{} part(s) to fetch", parts.len()));

    let download_path = build_download_path(output_dir, folder_structure, custom_folder_template, &path_meta, choice.ext)?;
    let download_dir = download_path
        .parent()
        .ok_or("Cannot determine download directory")?
        .to_path_buf();
    tokio::fs::create_dir_all(&download_dir).await.map_err(|e| e.to_string())?;
    let base_stem = download_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown")
        .to_string();

    emit_progress(app, track_key, &track.title, 5.0, "downloading");

    // The guard removes the temp file on any early return or panic until the
    // file is published.
    let (mut temp_guard, mut file) = create_temp_download_file(&download_path, track_key).await?;
    let temp_path = temp_guard.path().to_path_buf();

    let mut head: Vec<u8> = Vec::with_capacity(8);
    let mut written = 0u64;
    let count = parts.len();
    if choice.drm {
        let cdm = cdm_path.ok_or(DRM_MESSAGE)?;
        let init = match fetch_bytes(&http, &parts[0], bandwidth, speed_limit_kbps, &cancel_flag).await {
            Ok(Some(bytes)) => bytes,
            Ok(None) => {
                drop(file);
                cleanup_temp_file_async(&temp_path).await;
                return Ok(result(String::new(), &choice.label, "canceled"));
            }
            Err(e) => {
                drop(file);
                cleanup_temp_file_async(&temp_path).await;
                return Err(e);
            }
        };
        let key = match widevine_key(&http, cdm, pssh.as_deref().unwrap_or_default(), &license_token, &cancel_flag).await {
            Ok(Some(key)) => key,
            Ok(None) => {
                drop(file);
                cleanup_temp_file_async(&temp_path).await;
                return Ok(result(String::new(), &choice.label, "canceled"));
            }
            Err(e) => {
                drop(file);
                cleanup_temp_file_async(&temp_path).await;
                return Err(e);
            }
        };
        let cenc = match widevine::Cenc::new(&init, &key) {
            Ok(cenc) => cenc,
            Err(e) => {
                drop(file);
                cleanup_temp_file_async(&temp_path).await;
                return Err(e);
            }
        };
        if let Err(e) = file.write_all(&init).await {
            drop(file);
            cleanup_temp_file_async(&temp_path).await;
            return Err(e.to_string());
        }
        head.extend_from_slice(&init[..init.len().min(8)]);
        written += init.len() as u64;

        for (index, part) in parts.iter().enumerate().skip(1) {
            if cancel_flag.load(Ordering::Relaxed) {
                drop(file);
                cleanup_temp_file_async(&temp_path).await;
                return Ok(result(String::new(), &choice.label, "canceled"));
            }
            let segment = match fetch_bytes(&http, part, bandwidth, speed_limit_kbps, &cancel_flag).await {
                Ok(Some(bytes)) => bytes,
                Ok(None) => {
                    drop(file);
                    cleanup_temp_file_async(&temp_path).await;
                    return Ok(result(String::new(), &choice.label, "canceled"));
                }
                Err(e) => {
                    crate::logging::warn("soundcloud", format!("segment {}/{} failed: {}", index, count, e));
                    drop(file);
                    cleanup_temp_file_async(&temp_path).await;
                    return Err(e);
                }
            };
            let decrypted = match cenc.fragment(segment) {
                Ok(decrypted) => decrypted,
                Err(e) => {
                    drop(file);
                    cleanup_temp_file_async(&temp_path).await;
                    return Err(e);
                }
            };
            written += decrypted.len() as u64;
            if written > MAX_AUDIO_BYTES {
                drop(file);
                cleanup_temp_file_async(&temp_path).await;
                return Err("SoundCloud audio is too large".to_string());
            }
            file.write_all(&decrypted).await.map_err(|e| e.to_string())?;
            emit_progress(
                app,
                track_key,
                &track.title,
                5.0 + (index as f64 / count as f64) * 85.0,
                "downloading",
            );
        }
    } else {
        for (index, part) in parts.iter().enumerate() {
            let remaining = MAX_AUDIO_BYTES - written;
            let progress = |chunk: &[u8], part_done: u64, part_len: Option<u64>| {
                let missing = 8usize.saturating_sub(head.len());
                head.extend_from_slice(&chunk[..missing.min(chunk.len())]);
                written += chunk.len() as u64;
                // Segments advance progress one by one; a single progressive file
                // advances it by bytes.
                let fraction = match part_len {
                    Some(len) if count == 1 && len > 0 => (part_done as f64 / len as f64).min(1.0),
                    _ => index as f64 / count as f64,
                };
                emit_progress(app, track_key, &track.title, 5.0 + fraction * 85.0, "downloading");
            };
            let fetched = fetch_part(
                &http,
                part,
                &mut file,
                remaining,
                bandwidth,
                speed_limit_kbps,
                &cancel_flag,
                progress,
            )
            .await;
            match fetched {
                Ok(true) => {}
                Ok(false) => {
                    drop(file);
                    cleanup_temp_file_async(&temp_path).await;
                    return Ok(result(String::new(), &choice.label, "canceled"));
                }
                Err(e) => {
                    crate::logging::warn("soundcloud", format!("part {}/{} failed after {} bytes: {}", index + 1, count, written, e));
                    drop(file);
                    cleanup_temp_file_async(&temp_path).await;
                    return Err(e);
                }
            }
        }
    }

    if let Err(e) = file.flush().await {
        drop(file);
        cleanup_temp_file_async(&temp_path).await;
        return Err(e.to_string());
    }
    drop(file);

    if !looks_like(choice.ext, &head) {
        crate::logging::warn("soundcloud", format!("stream is not {} audio ({} bytes)", choice.ext, written));
        cleanup_temp_file_async(&temp_path).await;
        return Err(format!("SoundCloud did not send valid {} audio", choice.ext.trim_start_matches('.')));
    }

    crate::logging::info("soundcloud", format!("stream complete: {} bytes, tagging", written));
    emit_progress(app, track_key, &track.title, 92.0, "tagging");

    let Some(cover) = until_cancelled(fetch_cover(&http, &track.cover_large), &cancel_flag).await else {
        cleanup_temp_file_async(&temp_path).await;
        return Ok(result(String::new(), &choice.label, "canceled"));
    };
    if cancel_flag.load(Ordering::Relaxed) {
        cleanup_temp_file_async(&temp_path).await;
        return Ok(result(String::new(), &choice.label, "canceled"));
    }
    let tag_path = temp_path.clone();
    let tag_ext = choice.ext.to_string();
    let tag_track = TrackTags {
        title: track.title.clone(),
        artist: track.artist.clone(),
        album: track.album.clone(),
        track_number: 0,
        disc_number: 0,
        release_date: track.release_date.clone(),
        isrc: track.isrc.clone(),
    };
    // A panicking tagger is a tag failure like any other: the audio is intact.
    let tag_result = tokio::task::spawn_blocking(move || tags::write_tags(&tag_path, &tag_track, cover, &tag_ext))
        .await
        .unwrap_or_else(|e| Err(format!("Tagging task failed: {}", e)));
    if let Err(e) = tag_result {
        crate::logging::warn("soundcloud", format!("Tags not written: {}", e));
        let _ = app.emit(
            "tag-writing-error",
            serde_json::json!({ "track_id": track_key, "title": track.title, "error": e }),
        );
    }

    if cancel_flag.load(Ordering::Relaxed) {
        cleanup_temp_file_async(&temp_path).await;
        return Ok(result(String::new(), &choice.label, "canceled"));
    }

    let finalize_temp = temp_path.clone();
    let preferred_path = download_path.clone();
    let finalize_dir = download_dir.clone();
    let finalize_ext = choice.ext.to_string();
    let finalize_cancel = cancel_flag.clone();
    let finalized = tokio::task::spawn_blocking(move || {
        finalize_download_file(&finalize_temp, &preferred_path, &finalize_dir, &base_stem, &finalize_ext, &finalize_cancel)
    })
    .await
    .unwrap_or_else(|e| Err(format!("File finalization task failed: {}", e)));
    let download_path = match finalized {
        Ok(path) => path,
        Err(e) => {
            cleanup_temp_file_async(&temp_path).await;
            return Err(e);
        }
    };
    temp_guard.disarm();

    crate::logging::info(
        "soundcloud",
        format!("download complete: {}", crate::logging::detail(download_path.display())),
    );
    emit_progress(app, track_key, &track.title, 100.0, "complete");
    Ok(result(download_path.to_string_lossy().to_string(), &choice.label, "complete"))
}

fn result(file_path: String, actual_quality: &str, status: &str) -> DownloadResult {
    DownloadResult {
        file_path,
        requested_quality: REQUESTED_QUALITY.to_string(),
        actual_quality: actual_quality.to_string(),
        status: status.to_string(),
    }
}

/// Bitrate in kbps from a preset such as `aac_160k`; MP3 presets
/// (`mp3_0_1`, `mp3_standard`) are always 128.
fn bitrate(preset: &str, codec: &str) -> u32 {
    if codec == "MP3" {
        return 128;
    }
    preset
        .rsplit('_')
        .next()
        .and_then(|last| last.strip_suffix('k'))
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(128)
}

/// Picks the best stream SoundCloud serves in full: AAC or MP3 over HLS,
/// progressive MP3 and, once a Widevine device is configured, the encrypted
/// `ctr-encrypted-hls` AAC streams that many major-label tracks only offer.
/// FairPlay (`cbc-encrypted-hls`), snipped previews and the adaptive
/// `audio/mpegurl` master playlist are never selected.
fn select_transcoding(track: &Value, drm: bool) -> Result<Choice, String> {
    if track["policy"].as_str() == Some("BLOCK") {
        return Err("This SoundCloud track is not available in your country".to_string());
    }
    let mut best: Option<(u32, Choice)> = None;
    let (mut saw_encrypted, mut saw_snipped) = (false, false);
    for transcoding in track["media"]["transcodings"].as_array().into_iter().flatten() {
        let protocol = transcoding["format"]["protocol"].as_str().unwrap_or_default();
        let mime = transcoding["format"]["mime_type"].as_str().unwrap_or_default();
        let encrypted = protocol.contains("encrypted");
        if encrypted {
            saw_encrypted = true;
            // Only Widevine/CTR can be decrypted here; CBC is FairPlay.
            if !drm || protocol != "ctr-encrypted-hls" {
                continue;
            }
        }
        if transcoding["snipped"].as_bool() == Some(true) {
            saw_snipped = true;
            continue;
        }
        let progressive = if encrypted {
            false
        } else {
            match protocol {
                "progressive" => true,
                "hls" => false,
                _ => continue,
            }
        };
        let mime = mime.split_once(';').map_or(mime, |(kind, _)| kind).trim();
        let (ext, codec) = if mime.eq_ignore_ascii_case("audio/mpeg") {
            (".mp3", "MP3")
        } else if mime.eq_ignore_ascii_case("audio/mp4") {
            (".m4a", "AAC")
        } else {
            continue;
        };
        if encrypted && ext != ".m4a" {
            continue;
        }
        // The resolve request carries the client_id, so it may only go to api-v2.
        let Some(url) = transcoding["url"].as_str().filter(|url| url.starts_with(API_PREFIX)) else {
            continue;
        };
        let kbps = bitrate(transcoding["preset"].as_str().unwrap_or_default(), codec);
        // Higher bitrate wins; at equal bitrate a single progressive file wins.
        let score = kbps * 2 + u32::from(progressive);
        if best.as_ref().is_none_or(|(best_score, _)| score > *best_score) {
            best = Some((
                score,
                Choice {
                    url: url.to_string(),
                    progressive,
                    ext,
                    label: format!("SOUNDCLOUD_{}_{}", codec, kbps),
                    drm: encrypted,
                },
            ));
        }
    }
    match best {
        Some((_, choice)) => Ok(choice),
        None if saw_encrypted => Err(DRM_MESSAGE.to_string()),
        None if saw_snipped => Err(PREVIEW_MESSAGE.to_string()),
        None => Err("SoundCloud has no downloadable stream for this track".to_string()),
    }
}

/// Exchanges a transcoding URL for the signed stream (or playlist) URL, plus
/// the licence token that comes back with a DRM stream.
async fn stream_url(transcoding_url: &str, authorization: &str) -> Result<(Url, String), String> {
    let mut url = Url::parse(transcoding_url).map_err(|_| "Invalid SoundCloud stream URL".to_string())?;
    if !authorization.is_empty() {
        url.query_pairs_mut().append_pair("track_authorization", authorization);
    }
    let answer = api::api_url(url).await?;
    let stream = answer["url"]
        .as_str()
        .and_then(|url| Url::parse(url).ok())
        .filter(|url| url.scheme() == "https")
        .ok_or_else(|| "SoundCloud did not return a stream URL".to_string())?;
    // The field is `licenseAuthToken` today; the scan keeps a renamed field
    // working the way other SoundCloud clients look for it.
    let token = answer["licenseAuthToken"]
        .as_str()
        .map(str::to_string)
        .or_else(|| {
            answer.as_object()?.iter().find_map(|(key, value)| {
                let key = key.to_ascii_lowercase();
                let looks_right = key.contains("license") || key.contains("drm") || key.contains("token");
                (looks_right && value.is_string()).then(|| value.as_str().unwrap_or_default().to_string())
            })
        })
        .unwrap_or_default();
    Ok((stream, token))
}

async fn fetch_text(http: &reqwest::Client, url: &Url) -> Result<String, String> {
    let response = http
        .get(url.clone())
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .map_err(|e| format!("SoundCloud playlist request failed: {}", e.without_url()))?;
    if !response.status().is_success() {
        return Err(format!("SoundCloud playlist request failed ({})", response.status()));
    }
    let body = crate::audio::read_capped(response, MAX_PLAYLIST_BYTES, "SoundCloud playlist").await?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// The init section (`#EXT-X-MAP`) followed by every media segment of an HLS
/// media playlist, plus the Widevine PSSH when the playlist is encrypted.
/// Refuse master playlists, byte ranges and non-https URLs before fetching parts.
fn parse_hls(base: &Url, playlist: &str) -> Result<Hls, String> {
    const RANGE_ERROR: &str = "SoundCloud HLS byte ranges are not supported";
    if !playlist.trim_start().starts_with("#EXTM3U") {
        return Err("SoundCloud sent an invalid HLS playlist".to_string());
    }
    let resolve = |reference: &str| -> Result<Url, String> {
        base.join(reference)
            .ok()
            .filter(|url| url.scheme() == "https")
            .ok_or_else(|| "SoundCloud sent an invalid HLS segment URL".to_string())
    };
    let mut parts = Vec::new();
    let mut has_init = false;
    let mut pssh = None;
    let mut encrypted = false;
    for line in playlist.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if let Some(attributes) = line
            .strip_prefix("#EXT-X-KEY:")
            .or_else(|| line.strip_prefix("#EXT-X-SESSION-KEY:"))
        {
            let method = attributes
                .split(',')
                .find_map(|attribute| attribute.trim().strip_prefix("METHOD="))
                .unwrap_or("NONE");
            if method != "NONE" {
                encrypted = true;
                pssh = pssh.or_else(|| data_uri_pssh(attributes));
            }
        } else if line.starts_with("#EXT-X-STREAM-INF") {
            return Err("SoundCloud sent a master playlist instead of a media playlist".to_string());
        } else if line.starts_with("#EXT-X-BYTERANGE") {
            return Err(RANGE_ERROR.to_string());
        } else if let Some(attributes) = line.strip_prefix("#EXT-X-MAP:") {
            // Attribute names occur outside quoted strings; a signed URI may
            // itself contain commas or a query parameter called BYTERANGE.
            if attributes.split('"').step_by(2).flat_map(|s| s.split(',')).any(|attr| {
                attr.split_once('=').is_some_and(|(name, _)| name.trim() == "BYTERANGE")
            }) {
                return Err(RANGE_ERROR.to_string());
            }
            if !parts.is_empty() {
                return Err("SoundCloud sent an HLS playlist with several init sections".to_string());
            }
            let uri = attributes
                .split_once("URI=\"")
                .and_then(|(_, rest)| rest.split_once('"'))
                .map(|(uri, _)| uri)
                .filter(|uri| !uri.is_empty())
                .ok_or("SoundCloud sent an invalid HLS init section")?;
            parts.push(resolve(uri)?);
            has_init = true;
        } else if !line.starts_with('#') {
            parts.push(resolve(line)?);
        }
    }
    if parts.is_empty() {
        return Err("SoundCloud sent an empty HLS playlist".to_string());
    }
    if encrypted && pssh.is_none() {
        // A key Wavekeep cannot use: FairPlay, or a Widevine key without data.
        return Err(DRM_MESSAGE.to_string());
    }
    if (has_init || encrypted) && parts.len() < 2 {
        return Err("SoundCloud sent an HLS playlist without media segments".to_string());
    }
    Ok(Hls { parts, pssh })
}

/// The base64 PSSH wrapped in the `#EXT-X-KEY` data URI SoundCloud sends.
fn data_uri_pssh(attributes: &str) -> Option<String> {
    const PREFIX: &str = "data:text/plain;base64,";
    let start = attributes.find(PREFIX)? + PREFIX.len();
    let rest = &attributes[start..];
    Some(rest[..rest.find('"')?].to_string())
}

/// The Widevine content key for one DRM stream: read the device, build the
/// challenge, send it to SoundCloud's licence server, unwrap the answer.
/// `Ok(None)` means the download was cancelled.
async fn widevine_key(
    http: &reqwest::Client,
    cdm: &Path,
    pssh: &str,
    license_token: &str,
    cancel_flag: &AtomicBool,
) -> Result<Option<[u8; 16]>, String> {
    if cancel_flag.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let bytes = pssh_bytes(pssh)?;
    let pssh = widevine::parse_pssh(&bytes)?;
    let device = widevine::Device::load(cdm).await?;
    let challenge = widevine::Challenge::new(device, &pssh)?;
    let Some(license) = request_license(http, license_token, challenge.message(), cancel_flag).await? else {
        return Ok(None);
    };
    let key = challenge.content_key(&license)?;
    crate::logging::info("soundcloud", "Widevine licence accepted");
    Ok(Some(key))
}

fn pssh_bytes(pssh: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD
        .decode(pssh.trim())
        .map_err(|_| "SoundCloud sent invalid Widevine data".to_string())
}

/// POSTs the signed challenge to SoundCloud's licence server. Errors never
/// carry the URL: it holds the licence token.
async fn request_license(
    http: &reqwest::Client,
    token: &str,
    challenge: &[u8],
    cancel_flag: &AtomicBool,
) -> Result<Option<Vec<u8>>, String> {
    if token.is_empty() {
        return Err("SoundCloud did not return a licence token for this track".to_string());
    }
    let request = async {
        let mut url = Url::parse(LICENSE_URL).map_err(|_| "Invalid Widevine licence URL".to_string())?;
        url.query_pairs_mut().append_pair("license_token", token);
        let response = http
            .post(url)
            .header(reqwest::header::ACCEPT, "*/*")
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .header(reqwest::header::ORIGIN, "https://soundcloud.com")
            .header(reqwest::header::REFERER, "https://soundcloud.com/")
            .body(challenge.to_vec())
            .timeout(Duration::from_secs(60))
            .send()
            .await
            .map_err(|e| format!("SoundCloud licence request failed: {}", e.without_url()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("SoundCloud licence request failed ({})", status));
        }
        crate::audio::read_capped(response, MAX_LICENSE_BYTES, "SoundCloud licence").await
    };
    match until_cancelled(request, cancel_flag).await {
        Some(result) => result.map(Some),
        None => Ok(None),
    }
}

/// Fetches one segment into memory (it must be decrypted before it is
/// written). Retried once when the request fails before any byte arrived.
/// Returns `Ok(None)` when the download was cancelled.
async fn fetch_bytes(
    http: &reqwest::Client,
    url: &Url,
    bandwidth: &BandwidthLimiter,
    speed_limit_kbps: u32,
    cancel_flag: &AtomicBool,
) -> Result<Option<Vec<u8>>, String> {
    let mut body = Vec::new();
    let fetched = fetch_part(
        http, url, &mut body, MAX_PART_BYTES, bandwidth, speed_limit_kbps, cancel_flag, |_, _, _| {},
    )
    .await?;
    Ok(fetched.then_some(body))
}

fn check_part_length(received: u64, expected: Option<u64>) -> Result<(), String> {
    if received == 0 {
        return Err("SoundCloud sent an empty audio part".to_string());
    }
    if expected.is_some_and(|len| len != received) {
        return Err("SoundCloud sent an incomplete audio part".to_string());
    }
    Ok(())
}

/// Stream a progressive file or one HLS part to disk or memory. The client's
/// 30 s read timeout bounds stalls; a total deadline would also charge time
/// spent waiting for the shared bandwidth limiter. Cancellation interrupts
/// network waits, never a local write. `false` means the download was cancelled.
#[allow(clippy::too_many_arguments)]
async fn fetch_part(
    http: &reqwest::Client,
    url: &Url,
    output: &mut (impl AsyncWrite + Unpin),
    max_bytes: u64,
    bandwidth: &BandwidthLimiter,
    speed_limit_kbps: u32,
    cancel_flag: &AtomicBool,
    mut progress: impl FnMut(&[u8], u64, Option<u64>),
) -> Result<bool, String> {
    let mut retried = false;
    loop {
        let mut started = false;
        let outcome: Result<bool, String> = async {
            let Some(response) = until_cancelled(http.get(url.clone()).send(), cancel_flag).await else {
                return Ok(false);
            };
            let mut response = response.map_err(|e| format!("SoundCloud audio request failed: {}", e.without_url()))?;
            if !response.status().is_success() {
                return Err(format!("SoundCloud audio request failed ({})", response.status()));
            }
            let length = response.content_length();
            let mut received = 0u64;
            loop {
                let Some(read) = until_cancelled(response.chunk(), cancel_flag).await else {
                    return Ok(false);
                };
                let Some(chunk) = read.map_err(|e| format!("SoundCloud audio read failed: {}", e.without_url()))? else {
                    check_part_length(received, length)?;
                    return Ok(true);
                };
                if chunk.is_empty() {
                    continue;
                }
                // Once writing starts, even the first failed write can have
                // left partial bytes behind. Never append a retry to them.
                started = true;
                received += chunk.len() as u64;
                if received > max_bytes {
                    return Err("SoundCloud audio is too large".to_string());
                }
                bandwidth.acquire(chunk.len(), speed_limit_kbps, cancel_flag).await;
                if cancel_flag.load(Ordering::Relaxed) {
                    return Ok(false);
                }
                output.write_all(&chunk).await.map_err(|e| e.to_string())?;
                progress(&chunk, received, length);
            }
        }
        .await;
        match outcome {
            Err(e) if !started && !retried && !cancel_flag.load(Ordering::Relaxed) => {
                crate::logging::debug("soundcloud", format!("retrying part: {}", e));
                retried = true;
            }
            other => return other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn transcoding(preset: &str, protocol: &str, mime: &str, snipped: bool) -> Value {
        json!({
            "url": format!("https://api-v2.soundcloud.com/media/soundcloud:tracks:1/{}/stream/{}", preset, protocol),
            "preset": preset,
            "snipped": snipped,
            "format": { "protocol": protocol, "mime_type": mime }
        })
    }

    fn track(transcodings: Vec<Value>) -> Value {
        json!({ "policy": "MONETIZE", "media": { "transcodings": transcodings } })
    }

    const AAC: &str = "audio/mp4; codecs=\"mp4a.40.2\"";

    #[test]
    fn prefers_the_highest_unencrypted_bitrate() {
        // The shape SoundCloud sends today: AAC 160 and 96 over HLS plus the
        // adaptive master playlist.
        let choice = select_transcoding(
            &track(vec![
                transcoding("aac_96k", "hls", AAC, false),
                transcoding("abr_sq", "hls", "audio/mpegurl", false),
                transcoding("aac_160k", "hls", AAC, false),
            ]),
            false,
        )
        .unwrap();
        assert_eq!(choice.label, "SOUNDCLOUD_AAC_160");
        assert_eq!(choice.ext, ".m4a");
        assert!(!choice.progressive);
        assert!(!choice.drm);
        assert!(choice.url.contains("aac_160k"));
    }

    #[test]
    fn adaptive_master_never_beats_low_bitrate_aac() {
        let master = transcoding("abr_sq", "hls", "audio/mpegurl; codecs=mp4a", false);
        let low = transcoding("aac_96k", "hls", "Audio/MP4 ; codecs=mp4a", false);
        let choice = select_transcoding(&track(vec![master, low]), false).unwrap();
        assert_eq!(choice.label, "SOUNDCLOUD_AAC_96");
        for mime in ["audio/mpegurl", "audio/mp4a-latm"] {
            assert!(select_transcoding(&track(vec![transcoding("abr_sq", "hls", mime, false)]), false).is_err());
        }
    }

    #[test]
    fn prefers_progressive_mp3_over_hls_mp3_and_aac_160_over_mp3() {
        let mp3 = select_transcoding(
            &track(vec![
                transcoding("mp3_1_0", "hls", "audio/mpeg", false),
                transcoding("mp3_0_1", "progressive", "audio/mpeg", false),
            ]),
            false,
        )
        .unwrap();
        assert!(mp3.progressive);
        assert_eq!((mp3.ext, mp3.label.as_str()), (".mp3", "SOUNDCLOUD_MP3_128"));

        let aac = select_transcoding(
            &track(vec![
                transcoding("mp3_0_1", "progressive", "audio/mpeg", false),
                transcoding("aac_160k", "hls", AAC, false),
            ]),
            false,
        )
        .unwrap();
        assert_eq!(aac.label, "SOUNDCLOUD_AAC_160");
    }

    #[test]
    fn never_selects_encrypted_or_snipped_streams_without_a_device() {
        let drm = select_transcoding(
            &track(vec![
                transcoding("aac_256k", "ctr-encrypted-hls", AAC, false),
                transcoding("aac_160k", "cbc-encrypted-hls", AAC, false),
            ]),
            false,
        )
        .unwrap_err();
        assert_eq!(drm, DRM_MESSAGE);

        let preview = select_transcoding(
            &track(vec![transcoding("mp3_0_1", "progressive", "audio/mpeg", true)]),
            false,
        )
        .unwrap_err();
        assert_eq!(preview, PREVIEW_MESSAGE);

        // A full unencrypted stream still wins over a better encrypted one.
        let choice = select_transcoding(
            &track(vec![
                transcoding("aac_256k", "ctr-encrypted-hls", AAC, false),
                transcoding("aac_96k", "hls", AAC, false),
            ]),
            false,
        )
        .unwrap();
        assert_eq!(choice.label, "SOUNDCLOUD_AAC_96");
    }

    #[test]
    fn takes_the_widevine_stream_when_a_device_is_configured() {
        let choice = select_transcoding(
            &track(vec![
                transcoding("aac_256k", "ctr-encrypted-hls", AAC, false),
                transcoding("aac_160k", "hls", AAC, false),
            ]),
            true,
        )
        .unwrap();
        assert_eq!(choice.label, "SOUNDCLOUD_AAC_256");
        assert!(choice.drm);
        assert!(!choice.progressive);
        assert_eq!(choice.ext, ".m4a");

        // FairPlay is still unusable, and a low encrypted stream loses to a
        // higher unencrypted one.
        let plain = select_transcoding(
            &track(vec![
                transcoding("aac_96k", "ctr-encrypted-hls", AAC, false),
                transcoding("aac_160k", "hls", AAC, false),
            ]),
            true,
        )
        .unwrap();
        assert_eq!(plain.label, "SOUNDCLOUD_AAC_160");
        assert!(!plain.drm);
    }

    #[test]
    fn only_resolves_transcodings_on_api_v2() {
        let mut elsewhere = transcoding("aac_160k", "hls", AAC, false);
        elsewhere["url"] = json!("https://evil.example/media/stream/hls");
        assert!(select_transcoding(&track(vec![elsewhere]), false).is_err());
    }

    #[test]
    fn parses_fmp4_playlists_in_order_with_the_init_section_first() {
        let base = Url::parse("https://playback.media-streaming.soundcloud.cloud/x/aac_160k/id/playlist.m3u8?sig=1").unwrap();
        let playlist = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:10\n\
            #EXT-X-MAP:URI=\"https://playback.media-streaming.soundcloud.cloud/x/aac_160k/id/init.mp4?sig=2\"\n\
            #EXTINF:10.0,\nhttps://playback.media-streaming.soundcloud.cloud/x/aac_160k/id/data000.m4s?sig=3\n\
            #EXTINF:10.0,\ndata001.m4s?sig=4\n#EXT-X-ENDLIST\n";
        let hls = parse_hls(&base, playlist).unwrap();
        let paths: Vec<&str> = hls.parts.iter().map(|url| url.path()).collect();
        assert_eq!(paths, ["/x/aac_160k/id/init.mp4", "/x/aac_160k/id/data000.m4s", "/x/aac_160k/id/data001.m4s"]);
        assert_eq!(hls.parts[2].query(), Some("sig=4"));
        assert!(hls.pssh.is_none());
    }

    #[test]
    fn reads_the_widevine_pssh_from_the_key_line() {
        let base = Url::parse("https://playback.media-streaming.soundcloud.cloud/x/playlist.m3u8").unwrap();
        let playlist = "#EXTM3U\n\
            #EXT-X-KEY:METHOD=SAMPLE-AES-CTR,URI=\"data:text/plain;base64,AAAAW3Bzc2g\",KEYFORMAT=\"urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed\"\n\
            #EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:10,\nseg0.m4s\n";
        let hls = parse_hls(&base, playlist).unwrap();
        assert_eq!(hls.pssh.as_deref(), Some("AAAAW3Bzc2g"));
        assert_eq!(hls.parts.len(), 2);
    }

    #[test]
    fn refuses_encrypted_master_and_insecure_playlists() {
        let base = Url::parse("https://cf-hls-media.sndcdn.com/playlist.m3u8").unwrap();
        let fairplay = "#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://key\"\n#EXTINF:10,\nseg0.m4s\n";
        assert_eq!(parse_hls(&base, fairplay).unwrap_err(), DRM_MESSAGE);
        let unencrypted = "#EXTM3U\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:10,\nseg0.mp3\n";
        assert_eq!(parse_hls(&base, unencrypted).unwrap().parts.len(), 1);
        assert!(parse_hls(&base, "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nlow.m3u8\n").is_err());
        assert!(parse_hls(&base, "#EXTM3U\n#EXTINF:10,\nhttp://cf-hls-media.sndcdn.com/seg0.mp3\n").is_err());
        assert!(parse_hls(&base, "<html>").is_err());
        assert!(parse_hls(&base, "#EXTM3U\n#EXT-X-ENDLIST\n").is_err());
    }

    #[test]
    fn rejects_byte_ranges_on_media_or_initialization_sections() {
        let base = Url::parse("https://cf-hls-media.sndcdn.com/playlist.m3u8").unwrap();
        for directive in [
            "#EXT-X-BYTERANGE:256@1024",
            "#EXT-X-BYTERANGE:256",
            "#EXT-X-MAP:URI=\"all.mp4\",BYTERANGE=\"1024@0\"",
            "#EXT-X-MAP:BYTERANGE=\"1024@0\",URI=\"all.mp4\"",
        ] {
            let playlist = format!("#EXTM3U\n{directive}\nall.mp4\n");
            assert!(parse_hls(&base, &playlist).unwrap_err().contains("byte ranges"));
        }
        let playlist = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4?sig=x,BYTERANGE=y\"\nsegment.m4s\n";
        assert_eq!(parse_hls(&base, playlist).unwrap().parts[0].query(), Some("sig=x,BYTERANGE=y"));
    }

    #[test]
    fn initialization_is_not_media_and_every_part_must_supply_bytes() {
        let base = Url::parse("https://cf-hls-media.sndcdn.com/playlist.m3u8").unwrap();
        let init_only = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXT-X-ENDLIST\n";
        assert!(parse_hls(&base, init_only).unwrap_err().contains("without media segments"));
        assert!(check_part_length(0, None).is_err());
        assert!(check_part_length(0, Some(0)).is_err());
        assert!(check_part_length(8, Some(512)).is_err());
        assert!(check_part_length(512, None).is_ok());
        assert!(check_part_length(512, Some(512)).is_ok());
    }

    #[test]
    fn refuses_an_encrypted_playlist_without_media_segments() {
        let base = Url::parse("https://cf-hls-media.sndcdn.com/playlist.m3u8").unwrap();
        let playlist = "#EXTM3U\n\
            #EXT-X-KEY:METHOD=SAMPLE-AES-CTR,URI=\"data:text/plain;base64,AAAAW3Bzc2g\"\n\
            #EXT-X-MAP:URI=\"init.mp4\"\n#EXT-X-ENDLIST\n";
        assert!(parse_hls(&base, playlist).unwrap_err().contains("without media segments"));
    }

    #[tokio::test]
    async fn cancellation_interrupts_pending_license_work() {
        let flag = Arc::new(AtomicBool::new(false));
        let task_flag = flag.clone();
        let task = tokio::spawn(async move { until_cancelled(std::future::pending::<()>(), &task_flag).await });
        tokio::task::yield_now().await;
        flag.store(true, Ordering::Relaxed);
        let result = tokio::time::timeout(Duration::from_secs(2), task).await.unwrap().unwrap();
        assert!(result.is_none());
        assert_eq!(until_cancelled(async { 7 }, &AtomicBool::new(false)).await, Some(7));
    }

    #[test]
    fn reads_bitrates_from_presets() {
        assert_eq!(bitrate("aac_160k", "AAC"), 160);
        assert_eq!(bitrate("aac_96k", "AAC"), 96);
        assert_eq!(bitrate("mp3_0_1", "MP3"), 128);
        assert_eq!(bitrate("aac_hq", "AAC"), 128);
    }
}
