use super::*;

#[tauri::command]
#[allow(non_snake_case)]
pub async fn download_track(
    trackId: String,
    state: tauri::State<'_, AppState>,
    app: AppHandle,
) -> Result<DownloadResult, String> {
    crate::logging::info("download", format!("download_track command: {}", trackId));
    let cancel_flag = Arc::new(AtomicBool::new(false));
    {
        let mut cancellation_map = state.download_cancellations.lock().await;
        // Checked under the map lock; see `shut_down_and_exit`.
        if is_shutting_down() {
            crate::logging::warn("download", "rejected: app is exiting");
            return Err("Wavekeep is closing".to_string());
        }
        if cancellation_map.contains_key(&trackId) {
            crate::logging::warn("download", "rejected: already downloading");
            return Err("This track is already downloading".to_string());
        }
        cancellation_map.insert(trackId.clone(), cancel_flag.clone());
    }

    // The download runs in its own task. Tauri does not catch panics in async
    // commands, so a panic here would leave the promise pending forever and
    // the registration in place; in a task it becomes an ordinary error.
    let task = tauri::async_runtime::spawn(run_download(trackId.clone(), app.clone(), cancel_flag));
    let result = task.await.unwrap_or_else(|_| {
        // The panic itself is logged by the panic hook.
        Err("Download failed because of an internal error".to_string())
    });
    match &result {
        Ok(r) => crate::logging::info(
            "download",
            format!("download_track result: {} {}", r.status, crate::logging::detail(&r.file_path)),
        ),
        Err(e) => crate::logging::error("download", format!("download_track error: {}", e)),
    }

    // Always remove the registration, including authentication and refresh
    // failures that return before the streaming download begins.
    state.download_cancellations.lock().await.remove(&trackId);

    if let Ok(download) = &result {
        if !download.file_path.is_empty() {
            // The file is saved either way; without the grant only the Tag
            // Editor cannot open it outside the download folder.
            if let Err(e) = grant_audio_file(&state, &download.file_path).await {
                crate::logging::warn("download", format!("Could not approve the saved file: {}", e));
            }
        }
    }

    result
}

/// `execute_download_track` with owned arguments, so it can run in its own task.
async fn run_download(
    track_id: String,
    app: AppHandle,
    cancel_flag: Arc<AtomicBool>,
) -> Result<DownloadResult, String> {
    let state = app.state::<AppState>();
    execute_download_track(&track_id, &state, &app, cancel_flag).await
}

async fn execute_download_track(
    track_id: &str,
    state: &AppState,
    app: &AppHandle,
    cancel_flag: Arc<AtomicBool>,
) -> Result<DownloadResult, String> {
    if crate::spotify::is_spotify_track(track_id) {
        return execute_spotify_download(track_id, state, app, cancel_flag).await;
    }
    if crate::soundcloud::is_soundcloud_track(track_id) {
        return execute_soundcloud_download(track_id, state, app, cancel_flag).await;
    }
    if crate::youtube::is_youtube_track(track_id) {
        return execute_youtube_download(track_id, state, app, cancel_flag).await;
    }

    crate::deezer::deezer_id(track_id)?;
    let mut client = state.client.lock().await.as_ref().cloned()
        .ok_or("Not logged in. Please set your ARL token in Settings.")?;
    let (output_dir, quality, folder_structure, custom_folder_template, skip_existing, speed_limit_kbps) = {
        let settings = state.settings.lock().await;
        (
            settings.output_dir.clone(),
            settings.quality.clone(),
            settings.folder_structure.clone(),
            settings.custom_folder_template.clone(),
            settings.skip_existing_files,
            settings.download_speed_limit_kbps,
        )
    };

    let mut retry_error = None;
    loop {
        if retry_error.is_some() || (client.token.is_empty() && !client.arl.is_empty()) {
            let refresh = refresh_session(state, &client);
            let Some(refreshed) = crate::audio::until_cancelled(refresh, &cancel_flag).await else {
                return Ok(download::canceled(&quality, ""));
            };
            if cancel_flag.load(Ordering::Relaxed) {
                return Ok(download::canceled(&quality, ""));
            }
            client = refreshed.map_err(|error| match &retry_error {
                Some(original) => format!("Session expired. Please go to Settings and log in again. Error: {original}"),
                None => format!("Failed to refresh session: {error}"),
            })?;
        }

        let effective_quality = if client.user.as_ref().is_some_and(|u| u.is_free_account) && quality != "MP3_128" {
            crate::logging::info("deezer", format!("Free account: using MP3_128 instead of {}", quality));
            "MP3_128"
        } else {
            quality.as_str()
        };
        let result = download::download_track(
            &client,
            track_id,
            &output_dir,
            effective_quality,
            &folder_structure,
            &custom_folder_template,
            skip_existing,
            &state.bandwidth,
            speed_limit_kbps,
            app,
            cancel_flag.clone(),
        )
        .await;
        match result {
            Err(e) if retry_error.is_none() && crate::deezer::is_session_error(&e) => {
                if cancel_flag.load(Ordering::Relaxed) {
                    return Ok(download::canceled(effective_quality, ""));
                }
                crate::logging::warn("deezer", format!("Session problem ({}); logging in again and retrying once", e));
                retry_error = Some(e);
            }
            result => return result,
        }
    }
}

async fn execute_spotify_download(
    track_id: &str,
    state: &AppState,
    app: &AppHandle,
    cancel_flag: Arc<AtomicBool>,
) -> Result<DownloadResult, String> {
    let (client, output_dir, quality, folder_structure, custom_folder_template, skip_existing, speed_limit_kbps) = {
        let client = state
            .spotify
            .lock()
            .await
            .as_ref()
            .cloned()
            .ok_or("Not connected to Spotify. Open Settings and connect your account.")?;
        let settings = state.settings.lock().await;
        (
            client,
            settings.output_dir.clone(),
            settings.spotify_quality.clone(),
            settings.folder_structure.clone(),
            settings.custom_folder_template.clone(),
            settings.skip_existing_files,
            settings.download_speed_limit_kbps,
        )
    };

    crate::spotify::download::download_track(
        &client,
        track_id,
        &output_dir,
        &quality,
        &folder_structure,
        &custom_folder_template,
        skip_existing,
        &state.bandwidth,
        speed_limit_kbps,
        app,
        cancel_flag,
    )
    .await
}

async fn execute_soundcloud_download(
    track_id: &str,
    state: &AppState,
    app: &AppHandle,
    cancel_flag: Arc<AtomicBool>,
) -> Result<DownloadResult, String> {
    let (output_dir, folder_structure, custom_folder_template, skip_existing, speed_limit_kbps, cdm_path) = {
        let settings = state.settings.lock().await;
        (
            settings.output_dir.clone(),
            settings.folder_structure.clone(),
            settings.custom_folder_template.clone(),
            settings.skip_existing_files,
            settings.download_speed_limit_kbps,
            settings.soundcloud_cdm_path.clone(),
        )
    };
    // A configured device that vanished only turns DRM back off (and is logged);
    // it must not break plain SoundCloud downloads.
    let cdm_path = if cdm_path.is_empty() {
        None
    } else {
        match require_cdm_file(state, &cdm_path).await {
            Ok(path) => Some(path),
            Err(e) => {
                crate::logging::warn("soundcloud", format!("Widevine device unavailable: {}", e));
                None
            }
        }
    };

    crate::soundcloud::download::download_track(
        track_id,
        &output_dir,
        &folder_structure,
        &custom_folder_template,
        skip_existing,
        &state.bandwidth,
        speed_limit_kbps,
        cdm_path.as_deref(),
        app,
        cancel_flag,
    )
    .await
}

async fn execute_youtube_download(
    track_id: &str,
    state: &AppState,
    app: &AppHandle,
    cancel_flag: Arc<AtomicBool>,
) -> Result<DownloadResult, String> {
    let (output_dir, folder_structure, custom_folder_template, skip_existing, speed_limit_kbps) = {
        let settings = state.settings.lock().await;
        (
            settings.output_dir.clone(),
            settings.folder_structure.clone(),
            settings.custom_folder_template.clone(),
            settings.skip_existing_files,
            settings.download_speed_limit_kbps,
        )
    };
    crate::youtube::download::download_track(
        track_id,
        &output_dir,
        &folder_structure,
        &custom_folder_template,
        skip_existing,
        &state.bandwidth,
        speed_limit_kbps,
        app,
        cancel_flag,
    )
    .await
}

/// A retry belongs to the client that started the request, even if a new
/// login finishes while the request or its refresh is in flight.
pub(super) async fn refresh_session(state: &AppState, original: &DeezerClient) -> Result<DeezerClient, String> {
    let refreshed = DeezerClient::new(&original.arl).await?;
    if refreshed.user.as_ref().map(|u| u.id) != original.user.as_ref().map(|u| u.id) {
        return Err("Deezer returned a different account while refreshing the session".into());
    }
    let _settings_io = state.settings_io.lock().await;
    if state.settings.lock().await.arl == original.arl {
        let mut current = state.client.lock().await;
        if current.as_ref().is_some_and(|c| c.arl == original.arl && c.token == original.token) {
            *current = Some(refreshed.clone());
        }
    }
    Ok(refreshed)
}

#[tauri::command]
#[allow(non_snake_case)]
pub async fn cancel_download(
    trackId: String,
    state: tauri::State<'_, AppState>,
) -> Result<bool, String> {
    let cancellation_map = state.download_cancellations.lock().await;
    if let Some(flag) = cancellation_map.get(&trackId) {
        flag.store(true, Ordering::Relaxed);
        Ok(true)
    } else {
        Ok(false)
    }
}
