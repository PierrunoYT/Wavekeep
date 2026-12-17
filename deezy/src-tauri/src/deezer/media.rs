use super::*;

impl DeezerClient {
    pub async fn get_track(&self, track_id: &str) -> Result<Value, String> {
        let params = serde_json::json!({ "SNG_ID": deezer_id(track_id)? });
        let mut data = self.api_call("song.getData", Some(params)).await?;
        Ok(data.get_mut("results").map_or(Value::Null, Value::take))
    }

    pub async fn get_track_download_url(
        &self,
        track: &Value,
        quality: &str,
        fallback: bool,
    ) -> Result<(String, String), String> {
        let track_data = if track.get("DATA").is_some() {
            &track["DATA"]
        } else {
            track
        };

        if let (Some(track_token), Some(ref license_token)) =
            (track_data["TRACK_TOKEN"].as_str(), &self.license_token)
        {
            // Always try requested quality first to avoid unexpectedly
            // receiving lower quality from a multi-format media request.
            if let Some(result) = self
                .get_media_url(track_token, license_token, quality)
                .await?
            {
                return Ok(result);
            }

            if fallback {
                for fallback_quality in fallback_qualities(quality) {
                    if let Some(result) = self
                        .get_media_url(track_token, license_token, fallback_quality)
                        .await?
                    {
                        crate::logging::info(
                            "deezer",
                            format!("{} unavailable from the media API; using {}", quality, fallback_quality),
                        );
                        return Ok(result);
                    }
                }
            }
        }

        crate::logging::debug("deezer", "Media API gave no URL; trying the legacy download URL");
        let md5_origin = track_data["MD5_ORIGIN"]
            .as_str()
            .ok_or("Track unavailable (no MD5_ORIGIN)")?;

        let sng_id = extract_string_or_u64(&track_data["SNG_ID"])
            .ok_or("Track unavailable (no SNG_ID)")?;

        let media_version = track_data["MEDIA_VERSION"]
            .as_str()
            .ok_or("Track unavailable (no MEDIA_VERSION)")?;

        let quality_code = get_quality_code(quality);
        let url = crypto::encrypt_download_url(md5_origin, quality_code, &sng_id, media_version)?;

        let res = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;

        if res.status().is_success() {
            if let Some(len) = res.content_length() {
                if len > 0 {
                    return Ok((url, quality.to_string()));
                }
            }
        }

        if !fallback {
            return Err("Track not available in requested quality".into());
        }

        for q in fallback_qualities(quality) {
            let qc = get_quality_code(q);
            let url = crypto::encrypt_download_url(md5_origin, qc, &sng_id, media_version)?;
            // A failed probe only rules out this quality; try the next one.
            let res = match self.http.get(&url).send().await {
                Ok(res) => res,
                Err(e) => {
                    crate::logging::warn(
                        "deezer",
                        format!("Legacy URL probe for {} failed: {}", q, e.without_url()),
                    );
                    continue;
                }
            };

            if res.status().is_success() {
                if let Some(len) = res.content_length() {
                    if len > 0 {
                        crate::logging::info(
                            "deezer",
                            format!("{} unavailable from the legacy URL; using {}", quality, q),
                        );
                        return Ok((url, q.to_string()));
                    }
                }
            }
        }

        crate::logging::warn("deezer", "No working download URL found in any quality");
        Err("No working download URL found".into())
    }

    pub async fn get_album(&self, album_id: &str) -> Result<Value, String> {
        let url = format!("{}/album/{}", LEGACY_API_URL, deezer_id(album_id)?);
        let res = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;

        response_json(res).await
    }

    pub async fn get_album_cover(&self, cover_id: &str, size: u32) -> Result<Vec<u8>, String> {
        // Cover images should be well under 10 MiB; cap at 10 MiB to prevent
        // an unexpectedly large response from exhausting memory.
        const MAX_COVER_BYTES: usize = 10 * 1024 * 1024;

        // Cover IDs are hex hashes; anything else must not shape the URL path.
        if cover_id.is_empty() || cover_id.len() > 64 || !cover_id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err("Invalid cover ID".to_string());
        }
        let url = format!(
            "https://e-cdns-images.dzcdn.net/images/cover/{}/{}x{}.jpg",
            cover_id, size, size
        );
        let res = self.http.get(&url).send().await.map_err(|e| e.without_url().to_string())?;

        response_bytes(res, MAX_COVER_BYTES, "Cover image").await
    }

    async fn get_media_url(
        &self,
        track_token: &str,
        license_token: &str,
        quality: &str,
    ) -> Result<Option<(String, String)>, String> {
        let body = serde_json::json!({
            "license_token": license_token,
            "media": [{ "type": "FULL", "formats": [{ "cipher": "BF_CBC_STRIPE", "format": quality }] }],
            "track_tokens": [track_token]
        });
        let Ok(response) = self
            .http
            .post("https://media.deezer.com/v1/get_url")
            .json(&body)
            .send()
            .await
        else {
            return Ok(None);
        };
        media_response(response, quality).await
    }
}

// Inspect only errors, not signed source URLs or ordinary track_token fields.
fn token_error(value: &Value) -> bool {
    match value {
        Value::String(text) => is_session_error(text),
        Value::Array(errors) => errors.iter().any(token_error),
        Value::Object(error) => error.iter().any(|(key, value)| is_session_error(key) || token_error(value)),
        _ => false,
    }
}

fn media_session_error(item: &Value) -> bool {
    ["error", "errors", "message", "error_description"]
        .iter()
        .any(|key| item.get(*key).is_some_and(token_error))
        || ["data", "media"].iter().any(|key| {
            item.get(*key).and_then(Value::as_array).is_some_and(|items| items.iter().any(media_session_error))
        })
}

async fn media_response(
    response: reqwest::Response,
    quality: &str,
) -> Result<Option<(String, String)>, String> {
    // A token failure needs a fresh session, not a lower quality or a legacy
    // probe. Never forward the response text: it can echo a credential.
    const TOKEN_ERROR: &str = "Deezer media API rejected an authentication token";
    let status = response.status();
    if matches!(status.as_u16(), 401 | 403) {
        return Err(TOKEN_ERROR.into());
    }
    let Ok(body) = crate::audio::read_capped(response, MAX_JSON_RESPONSE_BYTES, "Deezer media").await else {
        return Ok(None);
    };
    let Ok(result) = serde_json::from_slice::<Value>(&body) else {
        return Ok(None);
    };
    if media_session_error(&result) {
        return Err(TOKEN_ERROR.into());
    }
    if !status.is_success() {
        return Ok(None);
    }
    Ok(media_source(&result, quality))
}

fn media_source(result: &Value, quality: &str) -> Option<(String, String)> {
    let item = result.get("data")?.as_array()?.first()?;
    let media = item.get("media")?.as_array()?.first()?;
    let source = media.get("sources")?.as_array()?.first()?;
    let url = source.get("url")?.as_str()?;
    if !is_allowed_deezer_url(&Url::parse(url).ok()?) {
        return None;
    }
    let format = media["format"].as_str().unwrap_or(quality);
    Some((url.to_string(), format.to_string()))
}

#[cfg(test)]
mod tests {
    use super::{is_session_error, media_response};

    fn response(status: u16, body: &'static str) -> reqwest::Response {
        tauri::http::Response::builder().status(status).body(body).unwrap().into()
    }

    #[tokio::test]
    async fn token_rejections_request_a_refresh_without_echoing_secrets() {
        for (status, body) in [
            (401, ""),
            (403, "Forbidden"),
            (400, r#"{"errors":[{"message":"Invalid license_token: secret"}]}"#),
            (200, r#"{"data":[{"errors":[{"code":"TRACK_TOKEN_EXPIRED"}]}]}"#),
            (200, r#"{"data":[{"media":[{"error":"Invalid CSRF"}]}]}"#),
        ] {
            let error = media_response(response(status, body), "FLAC").await.unwrap_err();
            assert!(is_session_error(&error));
            assert!(!error.contains("secret"));
        }
    }

    #[tokio::test]
    async fn ordinary_quality_errors_allow_fallback_and_signed_urls_are_not_token_errors() {
        let unavailable = r#"{"data":[{"errors":[{"message":"Unavailable format"}]}]}"#;
        assert_eq!(media_response(response(200, unavailable), "FLAC").await.unwrap(), None);
        let signed = r#"{"data":[{"media":[{"sources":[{"url":"https://cdn.dzcdn.net/audio?token=x"}],"format":"MP3_128"}]}]}"#;
        assert_eq!(
            media_response(response(200, signed), "FLAC").await.unwrap(),
            Some(("https://cdn.dzcdn.net/audio?token=x".into(), "MP3_128".into()))
        );
    }
}
