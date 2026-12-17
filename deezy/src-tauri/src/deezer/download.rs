use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use futures::StreamExt;
use id3::TagLike;
use serde_json::Value;
use tauri::Emitter;
use tokio::io::AsyncWriteExt;

use super::bandwidth::BandwidthLimiter;
use super::models::DownloadProgress;
use super::models::DownloadResult;
use super::{crypto, deezer_id, extract_string_or_u64, get_quality_ext, DeezerClient};
use crate::audio::{looks_like, until_cancelled};
use crate::paths::{
    build_download_path, cleanup_temp_file_async, create_temp_download_file,
    finalize_download_file, find_existing_download, parse_u32_from_value, TrackPathMeta,
};
use crate::settings::FolderStructure;

const MAX_TRACK_DOWNLOAD_BYTES: u64 = 1024 * 1024 * 1024; // 1 GiB safety cap
/// Extensions a track can be saved with. A file with any of them at the
/// destination counts as already downloaded, whatever quality was requested,
/// since the delivered quality can differ from the requested one.
const AUDIO_EXTENSIONS: [&str; 2] = [".mp3", ".flac"];

pub(crate) fn canceled(quality: &str, actual_quality: &str) -> DownloadResult {
    DownloadResult {
        file_path: String::new(),
        requested_quality: quality.to_string(),
        actual_quality: actual_quality.to_string(),
        status: "canceled".to_string(),
    }
}

fn song_id(track_data: &Value) -> Result<String, String> {
    let id = extract_string_or_u64(&track_data["SNG_ID"]).ok_or("Track unavailable (no SNG_ID)")?;
    deezer_id(&id)?;
    Ok(id)
}

fn validate_audio(ext: &str, bytes: &[u8]) -> Result<(), String> {
    // The MP4 container is called .m4a by the shared audio sniffer.
    let container = if ext == ".mp4" { ".m4a" } else { ext };
    if !looks_like(container, bytes) {
        return Err(format!("Deezer returned invalid {ext} audio"));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn download_track(
    client: &DeezerClient,
    track_id: &str,
    output_dir: &str,
    quality: &str,
    folder_structure: &FolderStructure,
    custom_folder_template: &str,
    skip_existing: bool,
    bandwidth: &BandwidthLimiter,
    speed_limit_kbps: u32,
    app: &tauri::AppHandle,
    cancel_flag: Arc<AtomicBool>,
) -> Result<DownloadResult, String> {
    let Some(track) = until_cancelled(client.get_track(track_id), &cancel_flag).await else {
        return Ok(canceled(quality, ""));
    };
    let track = track?;
    let track_data = track.get("DATA").unwrap_or(&track);
    // A malformed song must not count as a successful skip, even if its
    // display name matches an existing file.
    let sng_id = song_id(track_data)?;
    let mut full_title = track_data["SNG_TITLE"].as_str().unwrap_or("Unknown").to_string();
    if let Some(version) = track_data["VERSION"].as_str().filter(|s| !s.is_empty()) {
        full_title.push(' ');
        full_title.push_str(version);
    }

    emit_progress(app, track_id, &full_title, 0.0, "resolving");

    let mut path_meta = TrackPathMeta::from_deezer(track_data);
    path_meta.title = full_title.clone();

    if skip_existing {
        let existing = find_existing_download(
            output_dir,
            folder_structure,
            custom_folder_template,
            &path_meta,
            &AUDIO_EXTENSIONS,
        )
        .await?;
        if cancel_flag.load(Ordering::Relaxed) {
            return Ok(canceled(quality, ""));
        }
        if let Some(existing_path) = existing {
            emit_progress(app, track_id, &full_title, 100.0, "complete");
            return Ok(DownloadResult {
                file_path: existing_path.to_string_lossy().to_string(),
                requested_quality: quality.to_string(),
                actual_quality: String::new(),
                status: "skipped".to_string(),
            });
        }
    }

    let resolve = client.get_track_download_url(&track, quality, true);
    let Some(resolved) = until_cancelled(resolve, &cancel_flag).await else {
        return Ok(canceled(quality, ""));
    };
    let (url, actual_quality) = resolved?;

    let ext = get_quality_ext(&actual_quality);
    let bf_key = crypto::get_blowfish_key(&sng_id)?;

    let download_path = build_download_path(
        output_dir,
        folder_structure,
        custom_folder_template,
        &path_meta,
        ext,
    )?;
    let download_dir = download_path
        .parent()
        .ok_or("Cannot determine download directory")?
        .to_path_buf();

    tokio::fs::create_dir_all(&download_dir)
        .await
        .map_err(|e| e.to_string())?;

    let base_stem = download_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown")
        .to_string();

    emit_progress(app, track_id, &full_title, 5.0, "downloading");

    let Some(response) = until_cancelled(client.http.get(&url).send(), &cancel_flag).await else {
        return Ok(canceled(quality, &actual_quality));
    };
    let response = response.map_err(|e| format!("Download failed: {}", e.without_url()))?;

    let status = response.status();
    if !status.is_success() {
        return Err(if matches!(status.as_u16(), 401 | 403) {
            format!("Download authentication token rejected (HTTP {})", status.as_u16())
        } else {
            format!("Download server returned HTTP {}", status.as_u16())
        });
    }

    let total_size_opt = response.content_length();
    if let Some(total_size) = total_size_opt {
        if total_size == 0 {
            return Err("Download failed: empty response".to_string());
        }
        if total_size > MAX_TRACK_DOWNLOAD_BYTES {
            return Err(format!(
                "Download aborted: response too large ({} bytes)",
                total_size
            ));
        }
    }

    let total_size = total_size_opt.unwrap_or(0);
    // Atomically reserve a unique temporary file. Different tracks can resolve
    // to the same display filename, so deriving the temp path only from the
    // destination would let concurrent downloads truncate each other's data.
    // The guard removes the temp file on any early return or panic until the
    // file is published.
    let (mut temp_guard, file) = create_temp_download_file(&download_path, track_id).await?;
    let temp_download_path = temp_guard.path().to_path_buf();
    let mut file = tokio::io::BufWriter::new(file);
    let mut stream = response.bytes_stream();
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk_index = 0u64;
    let mut downloaded = 0u64;
    let mut received = 0u64;
    // One event per whole percent instead of one per 2 KiB chunk.
    let mut last_percent = 5u32;

    loop {
        let Some(next) = until_cancelled(stream.next(), &cancel_flag).await else {
            drop(file);
            cleanup_temp_file_async(&temp_download_path).await;
            return Ok(canceled(quality, &actual_quality));
        };
        let Some(item) = next else { break };

        let bytes = match item {
            Ok(bytes) => bytes,
            Err(e) => {
                drop(file);
                cleanup_temp_file_async(&temp_download_path).await;
                return Err(format!("Stream error: {}", e.without_url()));
            }
        };
        received = received.saturating_add(bytes.len() as u64);
        if received > MAX_TRACK_DOWNLOAD_BYTES {
            drop(file);
            cleanup_temp_file_async(&temp_download_path).await;
            return Err("Download aborted: file exceeds allowed size limit".to_string());
        }
        // Not reading the stream while waiting lets TCP flow control slow the
        // server down. A cancellation is picked up by the chunk loop below.
        bandwidth
            .acquire(bytes.len(), speed_limit_kbps, &cancel_flag)
            .await;
        buffer.extend_from_slice(&bytes);

        while buffer.len() >= 2048 {
            if cancel_flag.load(Ordering::Relaxed) {
                drop(file);
                cleanup_temp_file_async(&temp_download_path).await;
                return Ok(canceled(quality, &actual_quality));
            }

            let chunk: Vec<u8> = buffer.drain(..2048).collect();
            if downloaded.saturating_add(chunk.len() as u64) > MAX_TRACK_DOWNLOAD_BYTES {
                drop(file);
                cleanup_temp_file_async(&temp_download_path).await;
                return Err("Download aborted: file exceeds allowed size limit".to_string());
            }

            if chunk_index.is_multiple_of(3) {
                let decrypted = match crypto::decrypt_blowfish_chunk(&chunk, &bf_key) {
                    Ok(decrypted) => decrypted,
                    Err(e) => {
                        drop(file);
                        cleanup_temp_file_async(&temp_download_path).await;
                        return Err(format!("Decryption failed: {}", e));
                    }
                };
                if chunk_index == 0 {
                    validate_audio(ext, &decrypted)?;
                }
                if let Err(e) = file.write_all(&decrypted).await {
                    drop(file);
                    cleanup_temp_file_async(&temp_download_path).await;
                    return Err(e.to_string());
                }
            } else if let Err(e) = file.write_all(&chunk).await {
                drop(file);
                cleanup_temp_file_async(&temp_download_path).await;
                return Err(e.to_string());
            }

            chunk_index += 1;
            downloaded += chunk.len() as u64;

            if total_size > 0 {
                let percent = 5.0 + ((downloaded as f64 / total_size as f64) * 85.0).min(85.0);
                let whole_percent = percent as u32;
                if whole_percent != last_percent {
                    last_percent = whole_percent;
                    emit_progress(app, track_id, &full_title, percent, "downloading");
                }
            }
        }
    }

    if received == 0 {
        drop(file);
        cleanup_temp_file_async(&temp_download_path).await;
        return Err("Download failed: empty response".to_string());
    }

    // Handle remaining bytes (less than 2048 bytes).
    // Partial trailing chunks are never encrypted in Deezer's scheme,
    // so they are always written as-is.
    if !buffer.is_empty() {
        if cancel_flag.load(Ordering::Relaxed) {
            drop(file);
            cleanup_temp_file_async(&temp_download_path).await;
            return Ok(canceled(quality, &actual_quality));
        }
        if chunk_index == 0 {
            validate_audio(ext, &buffer)?;
        }

        if downloaded.saturating_add(buffer.len() as u64) > MAX_TRACK_DOWNLOAD_BYTES {
            drop(file);
            cleanup_temp_file_async(&temp_download_path).await;
            return Err("Download aborted: file exceeds allowed size limit".to_string());
        }
        if let Err(e) = file.write_all(&buffer).await {
            drop(file);
            cleanup_temp_file_async(&temp_download_path).await;
            return Err(e.to_string());
        }
    }
    if let Err(e) = file.flush().await {
        drop(file);
        cleanup_temp_file_async(&temp_download_path).await;
        return Err(e.to_string());
    }
    drop(file);

    if cancel_flag.load(Ordering::Relaxed) {
        return Ok(canceled(quality, &actual_quality));
    }
    emit_progress(app, track_id, &full_title, 92.0, "tagging");

    let tag_result = if matches!(ext, ".mp3" | ".flac") {
        let metadata = album_tags(client, track_data);
        let Some((album, cover)) = until_cancelled(metadata, &cancel_flag).await else {
            return Ok(canceled(quality, &actual_quality));
        };
        if cancel_flag.load(Ordering::Relaxed) {
            return Ok(canceled(quality, &actual_quality));
        }
        let write = if ext == ".mp3" { write_mp3_tags } else { write_flac_tags };
        let title = path_meta.title;
        tag_audio(&temp_download_path, move |copy| {
            let track_data = track.get("DATA").unwrap_or(&track);
            write(copy, &title, track_data, &album, cover)
        })
        .await
    } else {
        Ok(())
    };

    if let Err(e) = tag_result {
        // Tag writing failed — the audio file itself is intact and usable,
        // so we emit a warning event rather than failing the whole download.
        crate::logging::warn("deezer", format!("Tags not written: {}", e));
        let _ = app.emit("tag-writing-error", serde_json::json!({
            "track_id": track_id,
            "title": full_title,
            "error": e.to_string()
        }));
    }

    if cancel_flag.load(Ordering::Relaxed) {
        cleanup_temp_file_async(&temp_download_path).await;
        return Ok(canceled(quality, &actual_quality));
    }

    // Hard-linking is an atomic no-overwrite operation. If another concurrent
    // download claimed the preferred name first, retry with a numbered name.
    let finalize_temp_path = temp_download_path.clone();
    let preferred_path = download_path.clone();
    let finalize_dir = download_dir.clone();
    let finalize_stem = base_stem.clone();
    let finalize_ext = ext.to_string();
    let finalize_cancel_flag = cancel_flag.clone();
    let finalize_task = tokio::task::spawn_blocking(move || {
        finalize_download_file(
            &finalize_temp_path,
            &preferred_path,
            &finalize_dir,
            &finalize_stem,
            &finalize_ext,
            &finalize_cancel_flag,
        )
    });
    let finalize_result = match finalize_task.await {
        Ok(result) => result,
        Err(e) => {
            cleanup_temp_file_async(&temp_download_path).await;
            return Err(format!("File finalization task failed: {}", e));
        }
    };

    let download_path = match finalize_result {
        Ok(path) => path,
        Err(e) => {
            cleanup_temp_file_async(&temp_download_path).await;
            return Err(e);
        }
    };
    temp_guard.disarm();

    // Publication is the commit point. Cancellation after this point is too
    // late and must not remove a valid completed file.
    emit_progress(app, track_id, &full_title, 100.0, "complete");

    Ok(DownloadResult {
        file_path: download_path.to_string_lossy().to_string(),
        requested_quality: quality.to_string(),
        actual_quality,
        status: "complete".to_string(),
    })
}

/// Album metadata and artwork are optional. Keep both network waits inside
/// the same cancellable future, separate from the blocking file operation.
async fn album_tags(client: &DeezerClient, track_data: &Value) -> (Value, Option<Vec<u8>>) {
    let Some(id) = extract_string_or_u64(&track_data["ALB_ID"]).filter(|id| id != "0") else {
        return (Value::Null, None);
    };
    let Ok(album) = client.get_album(&id).await else {
        return (Value::Null, None);
    };
    let cover_id = album["cover_small"]
        .as_str()
        .and_then(|url| url.split_once("cover/"))
        .and_then(|(_, suffix)| suffix.split('/').next())
        .filter(|id| !id.is_empty());
    let cover = match cover_id {
        Some(id) => client.get_album_cover(id, 1000).await.ok(),
        None => None,
    };
    (album, cover)
}

async fn tag_audio(
    path: &Path,
    write: impl FnOnce(&Path) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    let path = path.to_path_buf();
    // Build the tags in the blocking task too: even a parser or writer
    // panic must leave a publishable original and only produce a warning.
    tokio::task::spawn_blocking(move || crate::tags::tag_copy(&path, write))
        .await
        .map_err(|_| "Deezer tagging task failed".to_string())?
}

fn genre(album: &Value) -> Option<&str> {
    album["genres"]["data"].as_array()?.first()?["name"].as_str()
}

fn write_mp3_tags(
    path: &Path,
    title: &str,
    track_data: &Value,
    album: &Value,
    cover: Option<Vec<u8>>,
) -> Result<(), String> {
    let mut tag = id3::Tag::new();

    tag.set_title(title);
    tag.set_artist(track_data["ART_NAME"].as_str().unwrap_or("Unknown"));
    tag.set_album(track_data["ALB_TITLE"].as_str().unwrap_or("Unknown"));

    if let Some(album_artist) = track_data["ART_NAME"].as_str() {
        tag.set_album_artist(album_artist);
    }

    if let Some(year) = release_year(track_data).and_then(|year| year.parse::<i32>().ok()) {
        tag.set_year(year);
    }

    if let Some(n) = parse_u32_from_value(&track_data["TRACK_NUMBER"]) {
        tag.set_track(n);
    }
    if let Some(n) = parse_u32_from_value(&track_data["DISK_NUMBER"]) {
        tag.set_disc(n);
    }

    if let Some(data) = cover {
        tag.add_frame(id3::Frame::with_content(
            "APIC",
            id3::Content::Picture(id3::frame::Picture {
                mime_type: "image/jpeg".to_string(),
                picture_type: id3::frame::PictureType::CoverFront,
                description: String::new(),
                data,
            }),
        ));
    }
    if let Some(name) = genre(album) {
        tag.set_genre(name);
    }
    if let Some(label) = album["label"].as_str() {
        tag.add_frame(id3::Frame::with_content("TPUB", id3::Content::Text(label.to_string())));
    }
    tag.write_to_path(path, id3::Version::Id3v24)
        .map_err(|e| format!("Tag write error: {}", e))
}

fn write_flac_tags(
    path: &Path,
    title: &str,
    track_data: &Value,
    album: &Value,
    cover: Option<Vec<u8>>,
) -> Result<(), String> {
    let mut tag = metaflac::Tag::read_from_path(path).map_err(|e| format!("FLAC read error: {}", e))?;
    tag.set_vorbis("TITLE", vec![title]);
    tag.set_vorbis("ARTIST", vec![track_data["ART_NAME"].as_str().unwrap_or("Unknown")]);
    tag.set_vorbis("ALBUM", vec![track_data["ALB_TITLE"].as_str().unwrap_or("Unknown")]);

    if let Some(album_artist) = track_data["ART_NAME"].as_str() {
        tag.set_vorbis("ALBUMARTIST", vec![album_artist]);
    }

    if let Some(year) = release_year(track_data) {
        tag.set_vorbis("DATE", vec![year]);
    }

    if let Some(n) = parse_u32_from_value(&track_data["TRACK_NUMBER"]) {
        tag.set_vorbis("TRACKNUMBER", vec![n.to_string()]);
    }
    if let Some(n) = parse_u32_from_value(&track_data["DISK_NUMBER"]) {
        tag.set_vorbis("DISCNUMBER", vec![n.to_string()]);
    }

    if let Some(data) = cover {
        tag.add_picture("image/jpeg", metaflac::block::PictureType::CoverFront, data);
    }
    if let Some(name) = genre(album) {
        tag.set_vorbis("GENRE", vec![name]);
    }
    if let Some(label) = album["label"].as_str() {
        tag.set_vorbis("LABEL", vec![label]);
    }
    tag.write_to_path(path).map_err(|e| format!("FLAC tag write error: {}", e))
}

fn emit_progress(
    app: &tauri::AppHandle,
    track_id: &str,
    title: &str,
    percent: f64,
    status: &str,
) {
    let _ = app.emit(
        "download-progress",
        DownloadProgress {
            track_id: track_id.to_string(),
            title: title.to_string(),
            percent,
            status: status.to_string(),
        },
    );
}

/// The first four bytes of `PHYSICAL_RELEASE_DATE`, or `None` when the date is
/// shorter or byte 4 falls inside a multibyte character (slicing would panic).
fn release_year(track_data: &Value) -> Option<&str> {
    track_data["PHYSICAL_RELEASE_DATE"].as_str()?.get(..4)
}

#[cfg(test)]
mod tests {
    use super::{release_year, song_id, tag_audio, validate_audio};
    use serde_json::json;

    #[test]
    fn invalid_song_metadata_cannot_be_skipped_or_resolved() {
        for track in [
            json!({}), json!({"SNG_ID": ""}), json!({"SNG_ID": -12}),
            json!({"SNG_ID": "123?"}), json!({"SNG_ID": "123456789012345678901"}),
        ] {
            assert!(song_id(&track).is_err());
        }
        assert_eq!(song_id(&json!({"SNG_ID": 42})).unwrap(), "42");
        assert_eq!(song_id(&json!({"SNG_ID": "123"})).unwrap(), "123");
    }

    #[test]
    fn rejects_error_pages_and_mismatched_containers_even_for_short_responses() {
        assert!(validate_audio(".mp3", b"<html>Access denied").is_err());
        assert!(validate_audio(".flac", b"ID3\x04\x00\x00\x00\x00\x00\x00").is_err());
        assert!(validate_audio(".mp3", b"\xff").is_err());
        assert!(validate_audio(".flac", b"fLaC\0\0\0\x22").is_ok());
        assert!(validate_audio(".mp4", b"\x00\x00\x00\x18ftyp").is_ok());
    }

    #[tokio::test]
    async fn panicking_tag_writer_leaves_the_original_audio_available() {
        let dest = std::env::temp_dir().join("wavekeep-deezer-tag-test.flac");
        let (guard, file) = crate::paths::create_temp_download_file(&dest, "123").await.unwrap();
        drop(file);
        let original = b"fLaC-original-audio";
        std::fs::write(guard.path(), original).unwrap();
        let result = tag_audio(guard.path(), |copy| {
            std::fs::write(copy, b"truncated").unwrap();
            panic!("tag writer panicked");
        }).await;
        assert!(result.is_err());
        assert_eq!(std::fs::read(guard.path()).unwrap(), original);
    }

    #[test]
    fn release_year_never_splits_a_character() {
        let year = |date: &str| release_year(&json!({ "PHYSICAL_RELEASE_DATE": date })).map(str::to_string);
        assert_eq!(year("2024-05-17"), Some("2024".to_string()));
        assert_eq!(year("2éé0"), None);
        assert_eq!(year("未定日期"), None);
        assert_eq!(year("202"), None);
        assert_eq!(release_year(&json!({})), None);
    }
}
