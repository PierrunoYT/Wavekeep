use super::*;

async fn current_client(state: &AppState) -> Result<DeezerClient, String> {
    state.client.lock().await.as_ref().cloned()
        .ok_or_else(|| "Not logged in. Set your ARL token in Settings.".to_string())
}

#[tauri::command]
pub async fn search_tracks(
    query: String,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<SearchResult>, String> {
    let client = current_client(&state).await?;
    client.search_tracks(&query, 20).await
}

#[tauri::command]
#[allow(non_snake_case)]
pub async fn get_track_by_id(
    trackId: String,
    state: tauri::State<'_, AppState>,
) -> Result<SearchResult, String> {
    let client = current_client(&state).await?;
    client.get_track_by_id(&trackId).await
}

#[tauri::command]
pub async fn search_albums(
    query: String,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<AlbumResult>, String> {
    let client = current_client(&state).await?;
    client.search_albums(&query, 20).await
}

#[tauri::command]
#[allow(non_snake_case)]
pub async fn get_album_tracks(
    albumId: String,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<SearchResult>, String> {
    let client = current_client(&state).await?;
    client.get_album_tracks(&albumId).await
}

#[tauri::command]
pub async fn search_artists(
    query: String,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<ArtistResult>, String> {
    let client = current_client(&state).await?;
    client.search_artists(&query, 20).await
}

#[tauri::command]
#[allow(non_snake_case)]
pub async fn get_artist_albums(
    artistId: String,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<AlbumResult>, String> {
    let client = current_client(&state).await?;
    client.get_artist_albums(&artistId).await
}

#[tauri::command]
pub async fn search_playlists(
    query: String,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<PlaylistResult>, String> {
    let client = current_client(&state).await?;
    client.search_playlists(&query, 20).await
}

#[tauri::command]
#[allow(non_snake_case)]
pub async fn get_playlist_tracks(
    playlistId: String,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<SearchResult>, String> {
    // Checked here too, so a malformed ID doesn't fall through to the private API.
    crate::deezer::deezer_id(&playlistId)?;
    let client = current_client(&state).await?;
    match client.get_playlist_tracks(&playlistId).await {
        Ok(tracks) => Ok(tracks),
        // The public API refuses private playlists, such as the user's own.
        Err(public_error) => with_session_retry(&state, client, async move |client| {
            client.get_private_playlist_tracks(&playlistId).await
        })
        .await
        .map_err(|private_error| format!("{private_error} (public playlist API: {public_error})")),
    }
}

#[tauri::command]
pub async fn get_loved_tracks(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<SearchResult>, String> {
    let client = current_client(&state).await?;
    with_session_retry(&state, client, async |client| client.get_loved_tracks().await).await
}

#[tauri::command]
pub async fn get_user_playlists(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<PlaylistResult>, String> {
    let client = current_client(&state).await?;
    with_session_retry(&state, client, async |client| client.get_user_playlists().await).await
}

/// Runs a private API call, re-authenticating and retrying once when the
/// session's CSRF token has expired.
async fn with_session_retry<T>(
    state: &AppState,
    client: DeezerClient,
    call: impl AsyncFn(&DeezerClient) -> Result<T, String>,
) -> Result<T, String> {
    match call(&client).await {
        Err(e) if crate::deezer::is_session_error(&e) => {
            let refreshed = super::downloads::refresh_session(state, &client).await.map_err(|_| {
                format!("Session expired. Please go to Settings and log in again. Error: {}", e)
            })?;
            call(&refreshed).await
        }
        result => result,
    }
}

