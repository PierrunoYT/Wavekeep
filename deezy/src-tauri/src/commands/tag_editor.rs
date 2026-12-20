use super::*;

const MAX_COVER_ART_BYTES: u64 = 20 * 1024 * 1024;
const MAX_AUDIO_FILE_BYTES: u64 = 1024 * 1024 * 1024;

// ── Tag Editor ────────────────────────────────────────────────────────────────

/// Open a file picker limited to MP3, FLAC, OGG and M4A files.
#[tauri::command]
pub async fn pick_audio_file(
    state: tauri::State<'_, AppState>,
    app: AppHandle,
) -> Result<Option<String>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();

    app.dialog()
        .file()
        .set_title("Select Audio File")
        .add_filter("Audio Files", &["mp3", "flac", "ogg", "m4a"])
        .pick_file(move |file_path| {
            let _ = tx.send(file_path.map(|p| p.to_string()));
        });

    let path = rx.await.unwrap_or(None);
    if let Some(ref path) = path {
        grant_audio_file(&state, path).await?;
    }
    Ok(path)
}

/// Open a file picker limited to image files (for cover art replacement).
#[tauri::command]
pub async fn pick_cover_image(
    state: tauri::State<'_, AppState>,
    app: AppHandle,
) -> Result<Option<String>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();

    app.dialog()
        .file()
        .set_title("Select Cover Image")
        .add_filter("Image Files", &["jpg", "jpeg", "png"])
        .pick_file(move |file_path| {
            let _ = tx.send(file_path.map(|p| p.to_string()));
        });

    let path = rx.await.unwrap_or(None);
    if let Some(ref path) = path {
        grant_image_file(&state, path).await?;
    }
    Ok(path)
}

/// Read an image file from disk and return it as a base64 data URL,
/// for previewing newly-picked cover art in the UI before saving.
#[tauri::command]
#[allow(non_snake_case)]
pub async fn read_image_as_data_url(
    filePath: String,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let filePath = require_image_file(&state, &filePath)
        .await?
        .to_string_lossy()
        .into_owned();
    run_blocking(move || read_image_as_data_url_blocking(filePath)).await
}

fn read_image_as_data_url_blocking(file_path: String) -> Result<String, String> {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as B64;

    let bytes = read_cover_image(&file_path)?;
    let mime = detect_image_mime(&bytes)?;
    Ok(format!("data:{};base64,{}", mime, B64.encode(&bytes)))
}

/// Read metadata tags from an MP3 or FLAC file.
#[tauri::command]
#[allow(non_snake_case)]
pub async fn read_file_tags(
    filePath: String,
    state: tauri::State<'_, AppState>,
) -> Result<FileTagData, String> {
    let filePath = require_audio_file(&state, &filePath)
        .await?
        .to_string_lossy()
        .into_owned();
    run_blocking(move || read_file_tags_blocking(filePath)).await
}

#[allow(non_snake_case)]
fn read_file_tags_blocking(filePath: String) -> Result<FileTagData, String> {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as B64;

    let path = std::path::Path::new(&filePath);
    validate_audio_file(path)?;

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "mp3" => {
            use id3::TagLike;
            // Only a missing tag means "empty". Any other read failure must surface,
            // otherwise the editor shows blank fields for a tag it couldn't parse.
            let tag = id3::no_tag_ok(id3::Tag::read_from_path(path))
                .map_err(|e| format!("Failed to read ID3 tag: {}", e))?
                .unwrap_or_default();

            let title        = tag.title().map(|s| s.to_string());
            let artist       = tag.artist().map(|s| s.to_string());
            let album        = tag.album().map(|s| s.to_string());
            let album_artist = tag.album_artist().map(|s| s.to_string());
            let year         = tag.year();
            let track_num    = tag.track();
            let total_tracks = tag.total_tracks();
            let disc         = tag.disc();
            let total_discs  = tag.total_discs();
            let genre        = tag.genre().map(|s| s.to_string());

            let label = tag.frames()
                .find(|f| f.id() == "TPUB")
                .and_then(|f| {
                    if let id3::Content::Text(t) = f.content() { Some(t.clone()) } else { None }
                });

            let comment = tag.comments().next().map(|c| c.text.clone());

            let (cover_data, cover_mime) = id3_shown_cover(&tag)
                .filter(|p| p.data.len() as u64 <= MAX_COVER_ART_BYTES)
                .map(|p| (
                    Some(B64.encode(&p.data)),
                    Some(p.mime_type.clone()),
                ))
                .unwrap_or((None, None));

            Ok(FileTagData {
                file_path: filePath,
                format: "mp3".to_string(),
                title, artist, album, album_artist,
                year, track: track_num, total_tracks, disc, total_discs,
                genre, label, comment, cover_data, cover_mime,
            })
        }
        "flac" => {
            let tag = metaflac::Tag::read_from_path(path)
                .map_err(|e| format!("FLAC read error: {}", e))?;

            let get = |key: &str| -> Option<String> {
                tag.get_vorbis(key)
                    .and_then(|mut v| v.next())
                    .map(|s| s.to_string())
            };

            let title        = get("TITLE");
            let artist       = get("ARTIST");
            let album        = get("ALBUM");
            let album_artist = get("ALBUMARTIST");
            let year         = get("DATE").as_deref().and_then(year_of_date);
            let track_num    = get("TRACKNUMBER").and_then(|v| v.parse::<u32>().ok());
            let total_tracks = get("TOTALTRACKS").or_else(|| get("TRACKTOTAL"))
                                   .and_then(|v| v.parse::<u32>().ok());
            let disc         = get("DISCNUMBER").and_then(|v| v.parse::<u32>().ok());
            let total_discs  = get("TOTALDISCS").or_else(|| get("DISCTOTAL"))
                                   .and_then(|v| v.parse::<u32>().ok());
            let genre        = get("GENRE");
            let label        = get("LABEL");
            let comment      = get("COMMENT");

            let (cover_data, cover_mime) = flac_shown_cover(&tag)
                .filter(|p| p.data.len() as u64 <= MAX_COVER_ART_BYTES)
                .map(|p| (
                    Some(B64.encode(&p.data)),
                    Some(p.mime_type.clone()),
                ))
                .unwrap_or((None, None));

            Ok(FileTagData {
                file_path: filePath,
                format: "flac".to_string(),
                title, artist, album, album_artist,
                year, track: track_num, total_tracks, disc, total_discs,
                genre, label, comment, cover_data, cover_mime,
            })
        }
        "ogg" | "m4a" => read_lofty_tags(path, filePath.clone(), &ext),
        _ => Err(format!("Unsupported file format: {}", ext)),
    }
}

/// Read tags from an OGG Vorbis or M4A file, the formats Spotify delivers that
/// the `id3` and `metaflac` paths above cannot handle.
fn read_lofty_tags(
    path: &std::path::Path,
    file_path: String,
    format: &str,
) -> Result<FileTagData, String> {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as B64;
    use lofty::file::TaggedFileExt;
    use lofty::tag::{Accessor, ItemKey};

    let tagged = lofty::read_from_path(path)
        .map_err(|e| format!("Failed to read {} tags: {}", format.to_uppercase(), e))?;
    let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else {
        return Ok(FileTagData {
            file_path,
            format: format.to_string(),
            title: None, artist: None, album: None, album_artist: None,
            year: None, track: None, total_tracks: None, disc: None, total_discs: None,
            genre: None, label: None, comment: None, cover_data: None, cover_mime: None,
        });
    };

    let text = |key: ItemKey| tag.get_string(key).map(str::to_string);
    let (cover_data, cover_mime) = lofty_shown_cover(tag)
        .filter(|p| p.data().len() as u64 <= MAX_COVER_ART_BYTES)
        .map(|p| (
            Some(B64.encode(p.data())),
            p.mime_type().map(|m| m.as_str().to_string()),
        ))
        .unwrap_or((None, None));

    Ok(FileTagData {
        file_path,
        format: format.to_string(),
        title: tag.title().map(|s| s.to_string()),
        artist: tag.artist().map(|s| s.to_string()),
        album: tag.album().map(|s| s.to_string()),
        album_artist: text(ItemKey::AlbumArtist),
        year: text(ItemKey::RecordingDate).as_deref().and_then(year_of_date),
        track: tag.track(),
        total_tracks: tag.track_total(),
        disc: tag.disk(),
        total_discs: tag.disk_total(),
        genre: tag.genre().map(|s| s.to_string()),
        label: text(ItemKey::Label),
        comment: tag.comment().map(|s| s.to_string()),
        cover_data,
        cover_mime,
    })
}

/// Write the editor's fields to an OGG Vorbis or M4A file.
fn write_lofty_tags(
    path: &std::path::Path,
    ext: &str,
    tags: &WriteTagData,
    new_cover: Option<Vec<u8>>,
) -> Result<(), String> {
    use lofty::config::WriteOptions;
    use lofty::file::{AudioFile, TaggedFileExt};
    use lofty::picture::{MimeType, Picture, PictureType};
    use lofty::tag::{Accessor, ItemKey, Tag, TagType};

    // Never write over a file we couldn't parse.
    let mut tagged = lofty::read_from_path(path)
        .map_err(|e| format!("Failed to read existing tags; not saving to avoid data loss: {}", e))?;

    let tag_type = if ext == "m4a" { TagType::Mp4Ilst } else { TagType::VorbisComments };
    if tagged.primary_tag_mut().is_none() {
        tagged.insert_tag(Tag::new(tag_type));
    }
    let tag = tagged
        .primary_tag_mut()
        .ok_or("Audio file does not accept tags")?;

    match non_empty(&tags.title)  { Some(v) => tag.set_title(v.to_string()),   None => tag.remove_title() }
    match non_empty(&tags.artist) { Some(v) => tag.set_artist(v.to_string()),  None => tag.remove_artist() }
    match non_empty(&tags.album)  { Some(v) => tag.set_album(v.to_string()),   None => tag.remove_album() }
    match non_empty(&tags.genre)  { Some(v) => tag.set_genre(v.to_string()),   None => tag.remove_genre() }
    match non_empty(&tags.comment){ Some(v) => tag.set_comment(v.to_string()), None => tag.remove_comment() }

    for (key, value) in [
        (ItemKey::AlbumArtist, non_empty(&tags.album_artist)),
        (ItemKey::Label, non_empty(&tags.label)),
    ] {
        tag.remove_key(key);
        if let Some(v) = value {
            tag.insert_text(key, v.to_string());
        }
    }

    tag.remove_track();
    tag.remove_track_total();
    if let Some(n) = tags.track {
        tag.set_track(n);
        if let Some(total) = tags.total_tracks { tag.set_track_total(total); }
    }
    tag.remove_disk();
    tag.remove_disk_total();
    if let Some(n) = tags.disc {
        tag.set_disk(n);
        if let Some(total) = tags.total_discs { tag.set_disk_total(total); }
    }

    // The editor only exposes the year. Keep a full date such as "2023-05-01"
    // when its year is unchanged.
    let existing_year = tag
        .get_string(ItemKey::RecordingDate)
        .and_then(year_of_date);
    if tags.year != existing_year {
        tag.remove_key(ItemKey::RecordingDate);
        if let Some(v) = tags.year {
            tag.insert_text(ItemKey::RecordingDate, v.to_string());
        }
    }

    let shown_type = lofty_shown_cover(tag).map(|p| p.pic_type());
    if tags.remove_cover {
        if let Some(t) = shown_type { tag.remove_picture_type(t); }
    } else if let Some(cover_bytes) = new_cover {
        let mime = match detect_image_mime(&cover_bytes)?.as_str() {
            "image/png" => MimeType::Png,
            _ => MimeType::Jpeg,
        };
        if let Some(t) = shown_type { tag.remove_picture_type(t); }
        tag.push_picture(
            Picture::unchecked(cover_bytes)
                .pic_type(PictureType::CoverFront)
                .mime_type(mime)
                .build(),
        );
    }

    tagged
        .save_to_path(path, WriteOptions::default())
        .map_err(|e| format!("Failed to write {} tags: {}", ext.to_uppercase(), e))
}

/// The picture the editor shows: the front cover, or else the first picture.
fn lofty_shown_cover(tag: &lofty::tag::Tag) -> Option<&lofty::picture::Picture> {
    use lofty::picture::PictureType;
    tag.pictures()
        .iter()
        .find(|p| p.pic_type() == PictureType::CoverFront)
        .or_else(|| tag.pictures().first())
}

/// Write metadata tags to an MP3 or FLAC file.
#[tauri::command]
#[allow(non_snake_case)]
pub async fn write_file_tags(
    filePath: String,
    mut tags: WriteTagData,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    let filePath = require_audio_file(&state, &filePath)
        .await?
        .to_string_lossy()
        .into_owned();
    if let Some(cover_path) = tags.new_cover_path.take() {
        tags.new_cover_path = Some(
            require_image_file(&state, &cover_path)
                .await?
                .to_string_lossy()
                .into_owned(),
        );
    }
    run_blocking(move || write_file_tags_blocking(filePath, tags)).await
}

#[allow(non_snake_case)]
fn write_file_tags_blocking(filePath: String, tags: WriteTagData) -> Result<(), String> {
    let path = std::path::Path::new(&filePath);
    validate_audio_file(path)?;

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();

    // Resolve new cover bytes once (used for both MP3 and FLAC branches)
    let new_cover: Option<Vec<u8>> = if let Some(ref cover_path) = tags.new_cover_path {
        let bytes = read_cover_image(cover_path)?;
        detect_image_mime(&bytes)?;
        Some(bytes)
    } else {
        None
    };

    // One write at a time: two edits of the same file would otherwise race on
    // the in-place write and on each other's safety copy.
    static WRITE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    with_backup(path, || write_tags_to(path, &ext, &tags, new_cover))
}

/// Writes the tags into the file at `path`, in place.
fn write_tags_to(
    path: &std::path::Path,
    ext: &str,
    tags: &WriteTagData,
    new_cover: Option<Vec<u8>>,
) -> Result<(), String> {
    match ext {
        "mp3" => {
            use id3::TagLike;

            // Never write over a tag we couldn't parse: that would delete every
            // existing frame, including the cover art.
            let mut tag = id3::no_tag_ok(id3::Tag::read_from_path(path))
                .map_err(|e| format!("Failed to read existing ID3 tag; not saving to avoid data loss: {}", e))?
                .unwrap_or_default();

            match non_empty(&tags.title)        { Some(v) => tag.set_title(v),        None => tag.remove_title() }
            match non_empty(&tags.artist)       { Some(v) => tag.set_artist(v),       None => tag.remove_artist() }
            match non_empty(&tags.album)        { Some(v) => tag.set_album(v),        None => tag.remove_album() }
            match non_empty(&tags.album_artist) { Some(v) => tag.set_album_artist(v), None => tag.remove_album_artist() }
            match tags.year                     { Some(v) => tag.set_year(v),         None => tag.remove_year() }
            match non_empty(&tags.genre)        { Some(v) => tag.set_genre(v),        None => tag.remove_genre() }

            // TRCK/TPOS hold "n/N". A total without a number can't be stored
            // (the id3 crate would invent "1/N"), so it is dropped instead.
            tag.remove_track();
            if let Some(n) = tags.track {
                tag.set_track(n);
                if let Some(total) = tags.total_tracks { tag.set_total_tracks(total); }
            }
            tag.remove_disc();
            if let Some(n) = tags.disc {
                tag.set_disc(n);
                if let Some(total) = tags.total_discs { tag.set_total_discs(total); }
            }

            tag.remove("TPUB");
            if let Some(v) = non_empty(&tags.label) {
                tag.add_frame(id3::Frame::with_content(
                    "TPUB",
                    id3::Content::Text(v.to_string()),
                ));
            }

            // The editor shows the first comment; any others are kept as they are.
            let mut comments: Vec<id3::frame::Comment> = tag.comments().cloned().collect();
            let (lang, description) = comments
                .first()
                .map(|c| (c.lang.clone(), c.description.clone()))
                .unwrap_or_else(|| ("eng".to_string(), String::new()));
            tag.remove("COMM");
            let others = if comments.is_empty() { Vec::new() } else { comments.split_off(1) };
            if let Some(v) = non_empty(&tags.comment) {
                tag.add_frame(id3::Frame::with_content(
                    "COMM",
                    id3::Content::Comment(id3::frame::Comment { lang, description, text: v.to_string() }),
                ));
            }
            for other in others {
                tag.add_frame(id3::Frame::with_content("COMM", id3::Content::Comment(other)));
            }

            // Remove or replace the picture the editor showed, which is not
            // always a front cover.
            let shown_type = id3_shown_cover(&tag).map(|p| p.picture_type);
            if tags.remove_cover {
                if let Some(t) = shown_type { tag.remove_picture_by_type(t); }
            } else if let Some(cover_bytes) = new_cover {
                let mime = detect_image_mime(&cover_bytes)?;
                if let Some(t) = shown_type { tag.remove_picture_by_type(t); }
                tag.add_frame(id3::Frame::with_content(
                    "APIC",
                    id3::Content::Picture(id3::frame::Picture {
                        mime_type: mime,
                        picture_type: id3::frame::PictureType::CoverFront,
                        description: String::new(),
                        data: cover_bytes,
                    }),
                ));
            }

            tag.write_to_path(path, id3::Version::Id3v24)
                .map_err(|e| format!("Failed to write MP3 tags: {}", e))?;
        }
        "flac" => {
            let mut tag = metaflac::Tag::read_from_path(path)
                .map_err(|e| format!("FLAC read error: {}", e))?;

            let mut set_or_remove = |keys: &[&str], value: Option<String>| {
                // The editor shows only the first value; an unchanged field keeps
                // all of its values (e.g. several ARTIST entries).
                if let Some(v) = &value {
                    if tag.get_vorbis(keys[0]).and_then(|mut e| e.next()) == Some(v.as_str()) {
                        return;
                    }
                }
                for key in keys { tag.remove_vorbis(key); }
                if let Some(v) = value { tag.set_vorbis(keys[0], vec![v]); }
            };
            let text = |v: &Option<String>| non_empty(v).map(str::to_string);
            let num = |v: Option<u32>| v.map(|n| n.to_string());

            set_or_remove(&["TITLE"],                      text(&tags.title));
            set_or_remove(&["ARTIST"],                     text(&tags.artist));
            set_or_remove(&["ALBUM"],                      text(&tags.album));
            set_or_remove(&["ALBUMARTIST"],                text(&tags.album_artist));
            set_or_remove(&["TRACKNUMBER"],                num(tags.track));
            set_or_remove(&["TOTALTRACKS", "TRACKTOTAL"],  num(tags.total_tracks));
            set_or_remove(&["DISCNUMBER"],                 num(tags.disc));
            set_or_remove(&["TOTALDISCS", "DISCTOTAL"],    num(tags.total_discs));
            set_or_remove(&["GENRE"],                      text(&tags.genre));
            set_or_remove(&["LABEL"],                      text(&tags.label));
            set_or_remove(&["COMMENT"],                    text(&tags.comment));

            // The editor only exposes the year. Keep a full DATE such as
            // "2023-05-01" when its year is unchanged.
            let existing_date = tag.get_vorbis("DATE").and_then(|mut v| v.next()).map(str::to_string);
            let existing_year = existing_date.as_deref().and_then(year_of_date);
            if tags.year != existing_year {
                tag.remove_vorbis("DATE");
                if let Some(v) = tags.year { tag.set_vorbis("DATE", vec![v.to_string()]); }
            }

            let shown_type = flac_shown_cover(&tag).map(|p| p.picture_type);
            if tags.remove_cover {
                if let Some(t) = shown_type { tag.remove_picture_type(t); }
            } else if let Some(cover_bytes) = new_cover {
                let mime = detect_image_mime(&cover_bytes)?;
                if let Some(t) = shown_type { tag.remove_picture_type(t); }
                tag.add_picture(&mime, metaflac::block::PictureType::CoverFront, cover_bytes);
            }

            tag.write_to_path(path)
                .map_err(|e| format!("Failed to write FLAC tags: {}", e))?;
        }
        "ogg" | "m4a" => write_lofty_tags(path, &ext, &tags, new_cover)?,
        _ => return Err(format!("Unsupported file format: {}", ext)),
    }

    Ok(())
}

/// The picture the editor shows: the front cover, or else the first picture.
fn id3_shown_cover(tag: &id3::Tag) -> Option<&id3::frame::Picture> {
    tag.pictures()
        .find(|p| p.picture_type == id3::frame::PictureType::CoverFront)
        .or_else(|| tag.pictures().next())
}

/// The picture the editor shows: the front cover, or else the first picture.
fn flac_shown_cover(tag: &metaflac::Tag) -> Option<&metaflac::block::Picture> {
    tag.pictures()
        .find(|p| p.picture_type == metaflac::block::PictureType::CoverFront)
        .or_else(|| tag.pictures().next())
}

/// A trimmed, non-empty text value, or `None` when the field was cleared.
fn non_empty(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|v| !v.is_empty())
}

/// The year from a date such as "2023" or "2023-05-01".
fn year_of_date(date: &str) -> Option<i32> {
    date.get(..4).and_then(|y| y.parse().ok())
}

/// Detect MIME type from image magic bytes.
fn detect_image_mime(bytes: &[u8]) -> Result<String, String> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Ok("image/jpeg".to_string())
    } else if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        Ok("image/png".to_string())
    } else {
        Err("Cover art must be a valid JPEG or PNG image".to_string())
    }
}

fn read_cover_image(path: &str) -> Result<Vec<u8>, String> {
    let metadata = std::fs::metadata(path)
        .map_err(|e| format!("Failed to inspect cover image: {}", e))?;
    if !metadata.is_file() {
        return Err("Cover image path is not a file".to_string());
    }
    if metadata.len() > MAX_COVER_ART_BYTES {
        return Err(format!(
            "Cover image is too large (maximum {} MiB)",
            MAX_COVER_ART_BYTES / 1024 / 1024
        ));
    }

    std::fs::read(path).map_err(|e| format!("Failed to read cover image: {}", e))
}

/// Where the safety copy of `path` goes: a hidden sibling, so a crash leaves
/// it next to the file it belongs to.
fn backup_path(path: &std::path::Path) -> std::path::PathBuf {
    let mut name: String = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut cut = name.len().min(64);
    while !name.is_char_boundary(cut) {
        cut -= 1;
    }
    name.truncate(cut);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    path.with_file_name(format!(".{}.{:08x}.wavekeep.bak", name, nanos ^ std::process::id()))
}

fn files_equal(a: &std::path::Path, b: &std::path::Path) -> std::io::Result<bool> {
    use std::io::Read;

    let (mut fa, mut fb) = (std::fs::File::open(a)?, std::fs::File::open(b)?);
    if fa.metadata()?.len() != fb.metadata()?.len() {
        return Ok(false);
    }
    let (mut ba, mut bb) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    loop {
        let n = fa.read(&mut ba)?;
        if n == 0 {
            return Ok(true);
        }
        fb.read_exact(&mut bb[..n])?;
        if ba[..n] != bb[..n] {
            return Ok(false);
        }
    }
}

/// Tag writers edit the file in place, so a failure half way (full disk,
/// a parser panic) could leave it damaged. A replace through a temporary file
/// would be safer for the bytes but loses hard links, ACLs and alternate data
/// streams, so this keeps the in-place write and adds a safety copy instead:
/// if `write` fails after touching the file, the original bytes are written
/// back into the same file.
fn with_backup<F>(path: &std::path::Path, write: F) -> Result<(), String>
where
    F: FnOnce() -> Result<(), String>,
{
    use std::io::Write;

    std::fs::metadata(path).map_err(|e| format!("Failed to inspect audio file: {}", e))?;
    let backup = backup_path(path);
    let mut source = std::fs::File::open(path)
        .map_err(|e| format!("Could not make a safety copy, so nothing was changed: {}", e))?;
    // `create_new` fails if a backup of that name exists; that file is not
    // ours, so it is only removed when this call created it.
    let mut copy = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&backup)
        .map_err(|e| format!("Could not make a safety copy, so nothing was changed: {}", e))?;
    let made = (|| -> std::io::Result<()> {
        std::io::copy(&mut source, &mut copy)?;
        copy.flush()?;
        crate::paths::sync_file(&copy)
    })();
    drop(copy);
    if let Err(e) = made {
        let _ = std::fs::remove_file(&backup);
        return Err(format!("Could not make a safety copy, so nothing was changed: {}", e));
    }

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(write))
        .unwrap_or_else(|_| Err("Writing the tags failed because of an internal error".to_string()));

    let error = match result {
        Ok(()) => {
            let _ = std::fs::remove_file(&backup);
            return Ok(());
        }
        Err(e) => e,
    };

    // Length and mtime cannot prove the file is untouched; the bytes can.
    if files_equal(path, &backup).unwrap_or(false) {
        let _ = std::fs::remove_file(&backup);
        return Err(error);
    }

    let restored = (|| -> std::io::Result<()> {
        let mut source = std::fs::File::open(&backup)?;
        let mut target = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(path)?;
        std::io::copy(&mut source, &mut target)?;
        target.flush()?;
        crate::paths::sync_file(&target)
    })();
    match restored {
        Ok(()) => {
            let _ = std::fs::remove_file(&backup);
            crate::logging::warn("tag-editor", "A tag write failed; the original file was restored");
            Err(format!("{} (the original file was restored)", error))
        }
        Err(e) => {
            crate::logging::error("tag-editor", format!("A tag write failed and the file could not be restored: {}", e));
            Err(format!(
                "{} (restoring the original failed: {}; a copy of it is at {})",
                error,
                e,
                backup.display()
            ))
        }
    }
}

fn validate_audio_file(path: &std::path::Path) -> Result<(), String> {
    let metadata = std::fs::metadata(path)
        .map_err(|e| format!("Failed to inspect audio file: {}", e))?;
    if !metadata.is_file() {
        return Err("Audio path is not a file".to_string());
    }
    if metadata.len() > MAX_AUDIO_FILE_BYTES {
        return Err("Audio file is too large to edit".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod backup_tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("wavekeep-tagtest-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn leftovers(dir: &std::path::Path) -> usize {
        std::fs::read_dir(dir)
            .unwrap()
            .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".wavekeep.bak"))
            .count()
    }

    #[test]
    fn success_keeps_the_new_bytes_and_removes_the_copy() {
        let dir = scratch("ok");
        let file = dir.join("a.mp3");
        std::fs::write(&file, b"original").unwrap();
        with_backup(&file, || std::fs::write(&file, b"edited").map_err(|e| e.to_string())).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"edited");
        assert_eq!(leftovers(&dir), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failure_after_damaging_the_file_restores_it() {
        let dir = scratch("restore");
        let file = dir.join("a.mp3");
        std::fs::write(&file, b"original bytes").unwrap();
        let error = with_backup(&file, || {
            std::fs::write(&file, b"half").unwrap();
            Err("disk full".to_string())
        })
        .unwrap_err();
        assert!(error.contains("disk full") && error.contains("restored"));
        assert_eq!(std::fs::read(&file).unwrap(), b"original bytes");
        assert_eq!(leftovers(&dir), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failure_before_touching_the_file_just_returns_the_error() {
        let dir = scratch("untouched");
        let file = dir.join("a.mp3");
        std::fs::write(&file, b"original").unwrap();
        let error = with_backup(&file, || Err("cannot parse".to_string())).unwrap_err();
        assert_eq!(error, "cannot parse");
        assert_eq!(std::fs::read(&file).unwrap(), b"original");
        assert_eq!(leftovers(&dir), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_panic_is_an_error_and_the_file_is_restored() {
        let dir = scratch("panic");
        let file = dir.join("a.mp3");
        std::fs::write(&file, b"original bytes").unwrap();
        let error = with_backup(&file, || {
            std::fs::write(&file, b"x").unwrap();
            panic!("parser bug");
        })
        .unwrap_err();
        assert!(error.contains("internal error"));
        assert_eq!(std::fs::read(&file).unwrap(), b"original bytes");
        assert_eq!(leftovers(&dir), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_copy_name_is_hidden_and_short() {
        let long = "x".repeat(300);
        let name = backup_path(std::path::Path::new(&format!("/m/{}.flac", long)));
        let name = name.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with('.') && name.ends_with(".wavekeep.bak") && name.len() < 100);
    }
}
