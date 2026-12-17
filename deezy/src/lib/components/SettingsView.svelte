<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { getContext, onMount } from 'svelte';
  import { version as appVersion } from '../../../package.json';
  import { checkForUpdate, downloadUpdate, installUpdate, openUpdatePage, updateBlocked, updateState } from '$lib/updates';
  import {
    loggedIn,
    spotifyConnected,
    spotifyUserName,
    userInfo,
    theme,
    notificationsEnabled,
    downloadDelaySeconds,
    maxConcurrentDownloads,
    MAX_CONCURRENT_DOWNLOADS_LIMIT,
    searchHistory,
    currentLocale,
    settingsArlDraft,
    type AppSettings,
    type FolderStructure,
    type QualityOption,
    type SpotifyQuality,
    type UserInfo,
    type Theme,
    type ArlStorageStatus
  } from '$lib/stores';
  import { notificationManager } from '$lib/notifications';
  import { _, locale } from 'svelte-i18n';
  import { supportedLocales } from '$lib/i18n';
  import ThemeManager from './ThemeManager.svelte';
  
  interface Props {
    onLoginSuccess?: () => void;
  }
  
  let { onLoginSuccess }: Props = $props();
  const prepareUpdate = getContext<() => Promise<boolean>>('prepareUpdate');
  const updateReady = $derived($updateState.phase === 'ready' || $updateState.phase === 'saveFailed');
  
  // Start from the saved draft. The effect below mirrors arl into the draft
  // store and runs before onMount, so restoring there would blank it first.
  let arl = $state($settingsArlDraft);
  let outputDir = $state('');
  let quality = $state<QualityOption>('MP3_320');
  let folderStructure = $state<FolderStructure>('flat');
  let customFolderTemplate = $state('{artist}/{release_date} - {album}/{track_number} - {title}');
  let currentTheme = $state<Theme>('dark');
  let customTheme = $state<string | null>(null);
  let enableNotifications = $state($notificationsEnabled);
  let enableSearchHistory = $state(true);
  let logTrackDetails = $state(true);
  let closeToTray = $state(true);
  let skipExistingFiles = $state(true);
  let downloadDelay = $state($downloadDelaySeconds);
  let speedLimitKbps = $state(0);
  let concurrentDownloads = $state($maxConcurrentDownloads);
  let selectedLocale = $state('en');
  let spotifyQuality = $state<SpotifyQuality>('very-high');
  let spotifyBusy = $state(false);
  let spotifyClientId = $state('');
  let savedSpotifyClientId = '';
  let soundcloudCdmPath = $state('');
  let showArl = $state(false);
  let saving = $state(false);
  let statusMsg = $state('');
  let statusType = $state<'success' | 'error' | 'info'>('info');
  let isFreeAccount = $derived(Boolean($userInfo?.is_free_account));
  let isLoggedIn = $state(false);
  let arlStorage = $state<ArlStorageStatus | null>(null);
  let arlStoredInPlainFile = $derived(arlStorage?.storage === 'plain_file');

  const VALID_QUALITIES: readonly string[] = ['MP3_128', 'MP3_320', 'FLAC'];
  const DELAY_PRESETS = [0, 2, 5, 10, 30, 60];
  // Kilobits per second. 1411 and 320 match FLAC and MP3 320 playback speed.
  const SPEED_LIMIT_PRESETS = [0, 10000, 5000, 2000, 1411, 320];
  const CONCURRENT_DOWNLOAD_OPTIONS = Array.from({ length: MAX_CONCURRENT_DOWNLOADS_LIMIT }, (_, i) => i + 1);
  const FLAC_PLAYBACK_KBPS = 1411;
  const MP3_PLAYBACK_KBPS = 320;

  // Keep a value set outside the presets (e.g. by editing settings.json) selectable.
  let delayOptions = $derived(withValue(DELAY_PRESETS, downloadDelay));
  let speedLimitOptions = $derived(withValue(SPEED_LIMIT_PRESETS, speedLimitKbps));

  function withValue(presets: number[], value: number): number[] {
    return presets.includes(value) ? presets : [...presets, value].sort((a, b) => a - b);
  }
  const MIN_ARL_LENGTH = 100;
  const FOLDER_TEMPLATE_PLACEHOLDERS = {
    artist: '{artist}',
    album: '{album}',
    title: '{title}',
    track_number: '{track_number}',
    disc_number: '{disc_number}',
    release_date: '{release_date}',
    release_year: '{release_year}'
  };

  $effect(() => {
    settingsArlDraft.set(arl);
  });

  $effect(() => {
    if (isFreeAccount && quality !== 'MP3_128') {
      quality = 'MP3_128';
    }
  });
  
  onMount(() => {
    let disposed = false;
    let unsubTheme = () => {};
    let unsubLocale = () => {};
    let unsubLoggedIn = () => {};

    void (async () => {
      try {
        const settings = await invoke<AppSettings>('get_settings');
        if (disposed) return;
        if (settings.output_dir) outputDir = settings.output_dir;
        if (settings.quality) quality = settings.quality;
        if (settings.folder_structure) folderStructure = settings.folder_structure;
        if (settings.custom_folder_template) customFolderTemplate = settings.custom_folder_template;
        if (settings.theme) currentTheme = settings.theme;
        customTheme = settings.custom_theme;
        if (settings.locale) selectedLocale = settings.locale;
        if (settings.enable_search_history !== undefined) {
          enableSearchHistory = settings.enable_search_history;
        }
        if (settings.log_track_details !== undefined) {
          logTrackDetails = settings.log_track_details;
        }
        if (settings.close_to_tray !== undefined) {
          closeToTray = settings.close_to_tray;
        }
        skipExistingFiles = settings.skip_existing_files ?? true;
        downloadDelay = settings.download_delay_seconds ?? 0;
        speedLimitKbps = settings.download_speed_limit_kbps ?? 0;
        concurrentDownloads = settings.max_concurrent_downloads ?? concurrentDownloads;
        spotifyQuality = settings.spotify_quality ?? 'very-high';
        spotifyClientId = settings.spotify_client_id ?? '';
        savedSpotifyClientId = spotifyClientId;
        soundcloudCdmPath = settings.soundcloud_cdm_path ?? '';
      } catch {
        // First run
      }

      if (disposed) return;
      await refreshArlStorage();
      if (disposed) return;

      // Subscribe to theme changes
      unsubTheme = theme.subscribe(t => currentTheme = t);
      
      // Subscribe to locale changes
      unsubLocale = currentLocale.subscribe(l => selectedLocale = l);

      // Subscribe to logged in state
      unsubLoggedIn = loggedIn.subscribe(val => isLoggedIn = val);
    })();

    return () => {
      disposed = true;
      unsubTheme();
      unsubLocale();
      unsubLoggedIn();
    };
  });
  
  async function pickFolder(): Promise<void> {
    try {
      const path = await invoke<string>('pick_folder');
      if (path) outputDir = path;
    } catch (err) {
      console.error('Folder picker failed:', err);
    }
  }

  function validateSettings(): { valid: boolean; error?: string } {
    const trimmedArl = arl.trim();

    if (trimmedArl && trimmedArl.length < MIN_ARL_LENGTH) {
      return { valid: false, error: $_('settings.status.arlInvalid') };
    }

    if (!outputDir.trim()) {
      return { valid: false, error: $_('settings.status.outputDirRequired') };
    }

    if (!VALID_QUALITIES.includes(quality)) {
      return { valid: false, error: $_('settings.status.qualityInvalid') };
    }

    if (folderStructure === 'custom' && !customFolderTemplate.trim()) {
      return { valid: false, error: $_('settings.status.customFolderTemplateRequired') };
    }

    return { valid: true };
  }
  
  async function refreshArlStorage(): Promise<void> {
    try {
      arlStorage = await invoke<ArlStorageStatus>('get_arl_storage_status');
    } catch (err) {
      console.error('Failed to read credential storage status:', err);
    }
  }

  async function saveSettings(): Promise<void> {
    const validation = validateSettings();
    if (!validation.valid) {
      showStatus(validation.error!, 'error');
      return;
    }

    const trimmedArl = arl.trim();
    saving = true;
    showStatus($_('settings.status.loggingIn'), 'info');

    try {
      const updates = {
        output_dir: outputDir.trim(),
        quality,
        folder_structure: folderStructure,
        custom_folder_template: customFolderTemplate.trim()
      };

      // Save preferences first: a rejected update must not touch the session.
      await invoke('update_settings', { updates });

      // Re-authenticate only when a new ARL was entered or nobody is logged in.
      // A failed login leaves the backend's existing session in place, so the
      // catch below must not clear loggedIn either.
      let user: UserInfo | null;
      if (trimmedArl) {
        try {
          user = await invoke<UserInfo>('login', { arl: trimmedArl });
        } catch (err) {
          // The draft only exists to survive view switches before saving; a
          // rejected ARL should not linger in memory, so it is pasted again.
          arl = '';
          settingsArlDraft.set('');
          throw err;
        }
      } else if ($loggedIn) {
        user = $userInfo;
      } else {
        user = await invoke<UserInfo | null>('auto_login');
      }

      if (!user) {
        // No Deezer session is valid: Spotify, SoundCloud and YouTube need none.
        showStatus($_('settings.status.saved'), 'success');
        return;
      }

      await refreshArlStorage();

      notificationManager.setEnabled(enableNotifications);
      notificationsEnabled.set(enableNotifications);

      loggedIn.set(true);
      userInfo.set(user);
      arl = '';
      settingsArlDraft.set('');

      showStatus($_('settings.status.loginSuccess'), 'success');

      if (onLoginSuccess) {
        clearTimeout(loginSuccessTimer);
        loginSuccessTimer = setTimeout(() => onLoginSuccess(), 1000);
      }
    } catch (err) {
      showStatus($_('settings.status.loginFailed', { values: { error: String(err) } }), 'error');
    } finally {
      saving = false;
    }
  }

  async function updateSetting<K extends keyof AppSettings>(key: K, value: AppSettings[K]): Promise<void> {
    try {
      await invoke('update_settings', { updates: { [key]: value } });
    } catch (err) {
      console.error(`Failed to save ${key} setting:`, err);
      throw err;
    }
  }

  async function connectSpotify(): Promise<void> {
    spotifyBusy = true;
    try {
      const status = await invoke<{ connected: boolean; name: string | null }>('spotify_login');
      spotifyConnected.set(status.connected);
      spotifyUserName.set(status.name ?? null);
      showStatus($_('settings.spotify.connectedStatus'), 'success');
    } catch (err) {
      showStatus(
        $_('settings.spotify.connectFailed', { values: { error: String(err) } }),
        'error'
      );
    } finally {
      spotifyBusy = false;
    }
  }

  async function disconnectSpotify(clientIdChanged = false): Promise<void> {
    spotifyBusy = true;
    try {
      await invoke('spotify_logout');
      if (clientIdChanged) showStatus($_('settings.spotify.clientIdSaved'), 'success');
      else showStatus($_('settings.spotify.disconnectedStatus'), 'info');
    } catch (err) {
      showStatus(
        $_('settings.spotify.disconnectFailed', { values: { error: String(err) } }),
        'error'
      );
    } finally {
      // The backend ends the active session before clearing saved credentials.
      spotifyConnected.set(false);
      spotifyUserName.set(null);
      spotifyBusy = false;
    }
  }

  async function changeSpotifyQuality(value: SpotifyQuality): Promise<void> {
    spotifyQuality = value;
    try {
      await updateSetting('spotify_quality', value);
    } catch (err) {
      console.error('Failed to save Spotify quality:', err);
    }
  }

  async function saveSpotifyClientId(): Promise<void> {
    const value = spotifyClientId.trim();
    if (value === savedSpotifyClientId) return;
    // The backend accepts only an empty value or 32 hex characters.
    if (value !== '' && !/^[0-9a-fA-F]{32}$/.test(value)) {
      showStatus($_('settings.spotify.clientIdInvalid'), 'error');
      return;
    }
    try {
      await updateSetting('spotify_client_id', value);
      savedSpotifyClientId = value;
      spotifyClientId = value;
      // Tokens are bound to the client ID that issued them. Log out even when
      // the store says "disconnected": the startup restore may still be
      // running, and the backend makes the logout wait for it.
      await disconnectSpotify(true);
    } catch (err) {
      console.error('Failed to save Spotify client ID:', err);
      showStatus(
        $_('settings.spotify.clientIdSaveFailed', { values: { error: String(err) } }),
        'error'
      );
    }
  }

  // Some SoundCloud tracks are only served Widevine-encrypted; the device
  // file lets the backend decrypt them. It never leaves this computer.
  async function pickSoundcloudCdm(): Promise<void> {
    try {
      const path = await invoke<string | null>('pick_cdm_file');
      if (!path) return;
      await updateSetting('soundcloud_cdm_path', path);
      soundcloudCdmPath = path;
      showStatus($_('settings.soundcloud.cdmSaved'), 'success');
    } catch (err) {
      console.error('Widevine device selection failed:', err);
      showStatus(
        $_('settings.soundcloud.cdmInvalid', { values: { error: String(err) } }),
        'error'
      );
    }
  }

  async function clearSoundcloudCdm(): Promise<void> {
    try {
      await updateSetting('soundcloud_cdm_path', '');
      soundcloudCdmPath = '';
      showStatus($_('settings.soundcloud.cdmCleared'), 'info');
    } catch (err) {
      console.error('Failed to clear the Widevine device:', err);
    }
  }

  async function changeTheme(newTheme: Theme): Promise<void> {
    currentTheme = newTheme;
    theme.set(newTheme);
    
    try {
      // A built-in theme replaces any custom one.
      await invoke('update_settings', { updates: { theme: newTheme, custom_theme: null } });
      customTheme = null;
    } catch (err) {
      console.error('Failed to save theme:', err);
    }
  }

  async function saveNotifications(): Promise<void> {
    notificationManager.setEnabled(enableNotifications);
    notificationsEnabled.set(enableNotifications);

    try {
      await updateSetting('notifications_enabled', enableNotifications);
    } catch (err) {
      console.error('Failed to save notification setting:', err);
    }
  }

  /** A switch that could not be saved goes back, so the screen shows what is stored. */
  function saveFailed(err: unknown): void {
    showStatus($_('settings.status.saveFailed', { values: { error: String(err) } }), 'error');
  }

  async function saveSearchHistory(): Promise<void> {
    try {
      await updateSetting('enable_search_history', enableSearchHistory);
    } catch (err) {
      enableSearchHistory = !enableSearchHistory;
      saveFailed(err);
    }
  }

  async function saveLogTrackDetails(): Promise<void> {
    try {
      await updateSetting('log_track_details', logTrackDetails);
    } catch (err) {
      logTrackDetails = !logTrackDetails;
      saveFailed(err);
    }
  }

  async function saveCloseToTray(): Promise<void> {
    try {
      await updateSetting('close_to_tray', closeToTray);
    } catch (err) {
      closeToTray = !closeToTray;
      saveFailed(err);
    }
  }

  async function saveSkipExistingFiles(): Promise<void> {
    try {
      await updateSetting('skip_existing_files', skipExistingFiles);
    } catch (err) {
      skipExistingFiles = !skipExistingFiles;
      saveFailed(err);
    }
  }

  async function saveDownloadDelay(): Promise<void> {
    downloadDelaySeconds.set(downloadDelay);
    try {
      await updateSetting('download_delay_seconds', downloadDelay);
    } catch (err) {
      console.error('Failed to save download delay setting:', err);
    }
  }

  async function saveConcurrentDownloads(): Promise<void> {
    maxConcurrentDownloads.set(concurrentDownloads);
    try {
      await updateSetting('max_concurrent_downloads', concurrentDownloads);
    } catch (err) {
      console.error('Failed to save simultaneous downloads setting:', err);
    }
  }

  async function saveSpeedLimit(): Promise<void> {
    try {
      await updateSetting('download_speed_limit_kbps', speedLimitKbps);
    } catch (err) {
      console.error('Failed to save download speed limit setting:', err);
    }
  }

  function formatSpeedLimit(kbps: number): string {
    if (kbps === 0) return $_('settings.speedLimit.unlimited');
    if (kbps === FLAC_PLAYBACK_KBPS) return $_('settings.speedLimit.flacPlayback', { values: { value: kbps } });
    if (kbps === MP3_PLAYBACK_KBPS) return $_('settings.speedLimit.mp3Playback', { values: { value: kbps } });
    if (kbps % 1000 === 0) return $_('settings.speedLimit.mbps', { values: { value: kbps / 1000 } });
    return $_('settings.speedLimit.kbps', { values: { value: kbps } });
  }

  async function clearSearchHistory(): Promise<void> {
    if (!confirm($_('settings.searchHistory.clearConfirm'))) {
      return;
    }

    try {
      await invoke('clear_search_history');
      searchHistory.set([]);
      showStatus($_('settings.status.historyCleared'), 'success', 3000);
    } catch (err) {
      showStatus($_('settings.status.clearHistoryFailed', { values: { error: String(err) } }), 'error');
    }
  }

  async function changeLocale(newLocale: string): Promise<void> {
    selectedLocale = newLocale;
    locale.set(newLocale);
    currentLocale.set(newLocale);
    
    try {
      await updateSetting('locale', newLocale);
    } catch (err) {
      console.error('Failed to save locale:', err);
    }
  }
  
  let statusTimer: ReturnType<typeof setTimeout> | undefined;
  let loginSuccessTimer: ReturnType<typeof setTimeout> | undefined;

  function showStatus(msg: string, type: 'success' | 'error' | 'info', clearAfterMs?: number): void {
    // An older message's timer must not clear a newer message.
    clearTimeout(statusTimer);
    statusMsg = msg;
    statusType = type;
    if (clearAfterMs) statusTimer = setTimeout(() => (statusMsg = ''), clearAfterMs);
  }
</script>

<div class="view">
  <h2>{$_('settings.title')}</h2>
  
  <div class="settings-form">
    <div class="form-group">
      <label for="arl-input">{$_('settings.arl.label')}</label>
      <p class="form-hint">
        {$_('settings.arl.hint')}
      </p>
      {#if arlStoredInPlainFile}
        <div class="arl-storage-warning">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <path d="M10.29 3.86 1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"/>
            <line x1="12" y1="9" x2="12" y2="13"/>
            <line x1="12" y1="17" x2="12.01" y2="17"/>
          </svg>
          <div>
            <strong>{$_('settings.arl.insecureStorageTitle')}</strong>
            <p>{$_('settings.arl.insecureStorageHint')}</p>
            {#if arlStorage?.reason}
              <p class="arl-storage-reason">{arlStorage.reason}</p>
            {/if}
          </div>
        </div>
      {/if}
      {#if isLoggedIn && !arl && arlStorage?.storage}
        <div class="arl-saved-indicator">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <path d="M22 11.08V12a10 10 0 1 1-5.93-9.14"/>
            <polyline points="22 4 12 14.01 9 11.01"/>
          </svg>
          <span>
            {arlStoredInPlainFile
              ? $_('settings.arl.savedPlainFile')
              : $_('settings.arl.savedKeyring')}
          </span>
        </div>
      {/if}
      <div class="input-row">
        <input 
          type={showArl ? 'text' : 'password'}
          id="arl-input"
          bind:value={arl}
          autocomplete="off"
          spellcheck="false"
          autocapitalize="off"
          autocorrect="off"
          placeholder={isLoggedIn && !arl ? 'Enter new ARL to update' : $_('settings.arl.placeholder')}
        />
        <button class="btn-icon" onclick={() => showArl = !showArl} title={$_('settings.arl.showHide')}>
          <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <path d="M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z"/>
            <circle cx="12" cy="12" r="3"/>
          </svg>
        </button>
      </div>
    </div>
    
    <div class="form-group">
      <label for="output-input">{$_('settings.outputDir.label')}</label>
      <div class="input-row">
        <input 
          type="text" 
          id="output-input" 
          value={outputDir}
          placeholder={$_('settings.outputDir.placeholder')}
          readonly
        />
        <button class="btn-secondary" onclick={pickFolder}>{$_('settings.outputDir.browse')}</button>
      </div>
    </div>
    
    <div class="form-group">
      <label for="quality-select">{$_('settings.quality.label')}</label>
      <select id="quality-select" bind:value={quality}>
        <option value="MP3_128">{$_('settings.quality.mp3_128')}</option>
        <option value="MP3_320" disabled={isFreeAccount}>
          {$_('settings.quality.mp3_320')}{isFreeAccount ? ' (Premium)' : ''}
        </option>
        <option value="FLAC" disabled={isFreeAccount}>
          {$_('settings.quality.flac')}{isFreeAccount ? ' (Premium)' : ''}
        </option>
      </select>
      {#if isFreeAccount}
        <p class="form-hint">{$_('settings.quality.freeHint')}</p>
      {/if}
    </div>

    <div class="form-group">
      <label for="spotify-quality-select">{$_('settings.spotify.label')}</label>
      <p class="form-hint">{$_('settings.spotify.hint')}</p>
      <div class="input-row spotify-row">
        {#if $spotifyConnected}
          <span class="form-hint spotify-account">
            {$_('settings.spotify.connectedAs', { values: { name: $spotifyUserName ?? 'Spotify' } })}
          </span>
          <button class="btn-secondary" onclick={() => disconnectSpotify()} disabled={spotifyBusy}>
            {$_('settings.spotify.disconnect')}
          </button>
        {:else}
          <button class="btn-secondary" onclick={connectSpotify} disabled={spotifyBusy}>
            {spotifyBusy ? $_('settings.spotify.waiting') : $_('settings.spotify.connect')}
          </button>
        {/if}
      </div>
      <label for="spotify-client-id">{$_('settings.spotify.clientIdLabel')}</label>
      <p class="form-hint">{$_('settings.spotify.clientIdHint')}</p>
      <input
        id="spotify-client-id"
        class="spotify-client-id-input"
        type="text"
        bind:value={spotifyClientId}
        onblur={saveSpotifyClientId}
        placeholder={$_('settings.spotify.clientIdPlaceholder')}
        autocomplete="off"
        spellcheck="false"
      />
      <select
        id="spotify-quality-select"
        value={spotifyQuality}
        onchange={(e) => changeSpotifyQuality(e.currentTarget.value as SpotifyQuality)}
      >
        <option value="normal">{$_('settings.spotify.quality.normal')}</option>
        <option value="high">{$_('settings.spotify.quality.high')}</option>
        <option value="very-high">{$_('settings.spotify.quality.veryHigh')}</option>
        <option value="lossless">{$_('settings.spotify.quality.lossless')}</option>
      </select>
    </div>
    
    <div class="form-group">
      <div class="label-text">{$_('settings.soundcloud.label')}</div>
      <p class="form-hint">{$_('settings.soundcloud.drmHint')}</p>
      <div class="input-row">
        <input
          type="text"
          value={soundcloudCdmPath || $_('settings.soundcloud.cdmNone')}
          readonly
        />
        <button class="btn-secondary" onclick={pickSoundcloudCdm}>
          {$_('settings.soundcloud.cdmBrowse')}
        </button>
        {#if soundcloudCdmPath}
          <button class="btn-secondary" onclick={clearSoundcloudCdm}>
            {$_('settings.soundcloud.cdmClear')}
          </button>
        {/if}
      </div>
    </div>

    <div class="form-group">
      <label for="folder-structure-select">{$_('settings.folderStructure.label')}</label>
      <p class="form-hint">
        {$_('settings.folderStructure.hint')}
      </p>
      <select id="folder-structure-select" bind:value={folderStructure}>
        <option value="flat">{$_('settings.folderStructure.flat')}</option>
        <option value="artist_track">{$_('settings.folderStructure.artistTrack')}</option>
        <option value="artist_album_track">{$_('settings.folderStructure.artistAlbumTrack')}</option>
        <option value="album_track">{$_('settings.folderStructure.albumTrack')}</option>
        <option value="custom">{$_('settings.folderStructure.custom')}</option>
      </select>
      {#if folderStructure === 'custom'}
        <input
          type="text"
          bind:value={customFolderTemplate}
          placeholder={$_('settings.folderStructure.customPlaceholder', { values: FOLDER_TEMPLATE_PLACEHOLDERS })}
        />
        <p class="form-hint">
          {$_('settings.folderStructure.customHint', { values: FOLDER_TEMPLATE_PLACEHOLDERS })}
        </p>
      {/if}
    </div>

    <div class="form-group">
      <div class="label-text">{$_('settings.skipExisting.label')}</div>
      <p class="form-hint">
        {$_('settings.skipExisting.hint')}
      </p>
      <label class="toggle-wrapper">
        <span class="toggle-container">
          <input 
            type="checkbox" 
            bind:checked={skipExistingFiles}
            onchange={saveSkipExistingFiles}
          />
          <span class="toggle-slider"></span>
        </span>
        <span class="toggle-label">
          {skipExistingFiles ? $_('settings.skipExisting.enabled') : $_('settings.skipExisting.disabled')}
        </span>
      </label>
    </div>

    <div class="form-group">
      <label for="concurrent-downloads-select">{$_('settings.concurrentDownloads.label')}</label>
      <p class="form-hint">
        {$_('settings.concurrentDownloads.hint')}
      </p>
      <select id="concurrent-downloads-select" bind:value={concurrentDownloads} onchange={saveConcurrentDownloads}>
        {#each CONCURRENT_DOWNLOAD_OPTIONS as count (count)}
          <option value={count}>{$_('settings.concurrentDownloads.count', { values: { count } })}</option>
        {/each}
      </select>
    </div>

    <div class="form-group">
      <label for="download-delay-select">{$_('settings.downloadDelay.label')}</label>
      <p class="form-hint">
        {$_('settings.downloadDelay.hint')}
      </p>
      <select id="download-delay-select" bind:value={downloadDelay} onchange={saveDownloadDelay}>
        {#each delayOptions as seconds (seconds)}
          <option value={seconds}>
            {seconds === 0 ? $_('settings.downloadDelay.none') : $_('settings.downloadDelay.seconds', { values: { count: seconds } })}
          </option>
        {/each}
      </select>
    </div>

    <div class="form-group">
      <label for="speed-limit-select">{$_('settings.speedLimit.label')}</label>
      <p class="form-hint">
        {$_('settings.speedLimit.hint')}
      </p>
      <select id="speed-limit-select" bind:value={speedLimitKbps} onchange={saveSpeedLimit}>
        {#each speedLimitOptions as kbps (kbps)}
          <option value={kbps}>{formatSpeedLimit(kbps)}</option>
        {/each}
      </select>
    </div>

    <div class="form-group">
      <div class="label-text">{$_('settings.theme.label')}</div>
      <p class="form-hint">
        {$_('settings.theme.hint')}
      </p>
      <div class="theme-selector">
        <button 
          class="theme-btn {currentTheme === 'light' ? 'active' : ''}"
          onclick={() => changeTheme('light')}
          type="button"
        >
          <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <circle cx="12" cy="12" r="5"/>
            <line x1="12" y1="1" x2="12" y2="3"/>
            <line x1="12" y1="21" x2="12" y2="23"/>
            <line x1="4.22" y1="4.22" x2="5.64" y2="5.64"/>
            <line x1="18.36" y1="18.36" x2="19.78" y2="19.78"/>
            <line x1="1" y1="12" x2="3" y2="12"/>
            <line x1="21" y1="12" x2="23" y2="12"/>
            <line x1="4.22" y1="19.78" x2="5.64" y2="18.36"/>
            <line x1="18.36" y1="5.64" x2="19.78" y2="4.22"/>
          </svg>
          {$_('settings.theme.light')}
        </button>
        <button 
          class="theme-btn {currentTheme === 'dark' ? 'active' : ''}"
          onclick={() => changeTheme('dark')}
          type="button"
        >
          <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/>
          </svg>
          {$_('settings.theme.dark')}
        </button>
        <button 
          class="theme-btn {currentTheme === 'system' ? 'active' : ''}"
          onclick={() => changeTheme('system')}
          type="button"
        >
          <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <rect x="2" y="3" width="20" height="14" rx="2" ry="2"/>
            <line x1="8" y1="21" x2="16" y2="21"/>
            <line x1="12" y1="17" x2="12" y2="21"/>
          </svg>
          {$_('settings.theme.system')}
        </button>
      </div>
    </div>

    <div class="form-group">
      <div class="label-text">{$_('settings.language.label')}</div>
      <p class="form-hint">
        {$_('settings.language.hint')}
      </p>
      <select bind:value={selectedLocale} onchange={() => changeLocale(selectedLocale)}>
        {#each supportedLocales as loc}
          <option value={loc.code}>{loc.name}</option>
        {/each}
      </select>
    </div>

    <div class="form-group">
      <div class="label-text">{$_('settings.notifications.label')}</div>
      <p class="form-hint">
        {$_('settings.notifications.hint')}
      </p>
      <label class="toggle-wrapper">
        <span class="toggle-container">
          <input 
            type="checkbox" 
            bind:checked={enableNotifications}
            onchange={saveNotifications}
          />
          <span class="toggle-slider"></span>
        </span>
        <span class="toggle-label">
          {enableNotifications ? $_('settings.notifications.enabled') : $_('settings.notifications.disabled')}
        </span>
      </label>
    </div>

    <div class="form-group">
      <div class="label-text">{$_('settings.searchHistory.label')}</div>
      <p class="form-hint">
        {$_('settings.searchHistory.hint')}
      </p>
      <label class="toggle-wrapper">
        <span class="toggle-container">
          <input 
            type="checkbox" 
            bind:checked={enableSearchHistory}
            onchange={saveSearchHistory}
          />
          <span class="toggle-slider"></span>
        </span>
        <span class="toggle-label">
          {enableSearchHistory ? $_('settings.searchHistory.enabled') : $_('settings.searchHistory.disabled')}
        </span>
      </label>
      <button 
        class="btn-clear-history" 
        onclick={clearSearchHistory}
        type="button"
      >
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <polyline points="3 6 5 6 21 6"/>
          <path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>
        </svg>
        {$_('settings.searchHistory.clear')}
      </button>
    </div>

    <div class="form-group">
      <div class="label-text">{$_('settings.logDetails.label')}</div>
      <p class="form-hint">
        {$_('settings.logDetails.hint')}
      </p>
      <label class="toggle-wrapper">
        <span class="toggle-container">
          <input
            type="checkbox"
            bind:checked={logTrackDetails}
            onchange={saveLogTrackDetails}
          />
          <span class="toggle-slider"></span>
        </span>
        <span class="toggle-label">
          {logTrackDetails ? $_('settings.logDetails.enabled') : $_('settings.logDetails.disabled')}
        </span>
      </label>
    </div>

    <div class="form-group">
      <div class="label-text">{$_('settings.closeToTray.label')}</div>
      <p class="form-hint">
        {$_('settings.closeToTray.hint')}
      </p>
      <label class="toggle-wrapper">
        <span class="toggle-container">
          <input 
            type="checkbox" 
            bind:checked={closeToTray}
            onchange={saveCloseToTray}
          />
          <span class="toggle-slider"></span>
        </span>
        <span class="toggle-label">
          {closeToTray ? $_('settings.closeToTray.enabled') : $_('settings.closeToTray.disabled')}
        </span>
      </label>
    </div>

    <div class="form-group">
      <div class="label-text">{$_('updates.title', { values: { version: appVersion } })}</div>
      <p class="form-hint" role="status">
        {$_(`updates.${updateReady && $updateBlocked ? 'blocked' : $updateState.phase}`, { values: { version: $updateState.version ?? '' } })}
      </p>
      {#if $updateState.phase === 'available'}
        <button class="btn-secondary" onclick={downloadUpdate}>{$_('updates.download')}</button>
      {:else if updateReady}
        <button class="btn-primary" disabled={$updateBlocked} onclick={() => installUpdate(prepareUpdate)}>
          {$_('updates.install')}
        </button>
      {:else if !['checking', 'downloading', 'installing'].includes($updateState.phase)}
        <button class="btn-secondary" onclick={checkForUpdate}>{$_('updates.check')}</button>
        {#if ['manual', 'failed', 'openFailed'].includes($updateState.phase)}
          <button class="btn-secondary" onclick={openUpdatePage}>{$_('updates.releases')}</button>
        {/if}
      {/if}
    </div>

    <div class="form-actions">
      <button 
        class="btn-primary" 
        onclick={saveSettings}
        disabled={saving}
      >
        {saving ? $_('settings.actions.saving') : $_('settings.actions.save')}
      </button>
    </div>
    
    {#if statusMsg}
      <div class="status-message {statusType}">
        {statusMsg}
      </div>
    {/if}
  </div>
  
  <ThemeManager />
</div>

<style>
  .view {
    padding: 28px 32px;
    height: 100%;
    overflow-y: auto;
  }
  
  h2 {
    font-size: 24px;
    font-weight: 700;
    margin-bottom: 24px;
  }
  
  .settings-form {
    max-width: 560px;
  }
  
  .form-group {
    margin-bottom: 24px;
  }
  
  .form-group label,
  .form-group .label-text {
    display: block;
    font-size: 14px;
    font-weight: 600;
    margin-bottom: 6px;
  }
  
  .form-hint {
    font-size: 12px;
    color: var(--text-tertiary);
    margin-bottom: 10px;
    line-height: 1.5;
  }

  .arl-saved-indicator {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 14px;
    margin-bottom: 10px;
    border-radius: var(--radius);
    background: rgba(29, 185, 84, 0.1);
    border: 1px solid rgba(29, 185, 84, 0.2);
    color: var(--success);
    font-size: 13px;
    font-weight: 500;
  }

  .arl-saved-indicator svg {
    flex-shrink: 0;
  }

  .arl-storage-warning {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 12px 14px;
    margin-bottom: 10px;
    border-radius: var(--radius);
    background: rgba(255, 171, 0, 0.1);
    border: 1px solid rgba(255, 171, 0, 0.25);
    color: var(--warning);
    font-size: 13px;
  }

  .arl-storage-warning svg {
    flex-shrink: 0;
    margin-top: 1px;
  }

  .arl-storage-warning p {
    margin: 4px 0 0;
    color: var(--text-secondary);
    line-height: 1.5;
  }

  .arl-storage-reason {
    font-family: monospace;
    font-size: 11px;
    color: var(--text-tertiary);
    overflow-wrap: anywhere;
  }
  
  .input-row {
    display: flex;
    gap: 8px;
  }
  
  .input-row input {
    flex: 1;
  }

  .spotify-row {
    align-items: center;
    gap: 12px;
    margin-bottom: 12px;
  }

  .spotify-client-id-input {
    margin-bottom: 12px;
  }

  .spotify-account {
    margin-bottom: 0;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  
  input[type="text"],
  input[type="password"] {
    width: 100%;
    padding: 10px 14px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-elevated);
    color: var(--text-primary);
    font-size: 14px;
    outline: none;
    transition: border-color 0.2s;
    font-family: inherit;
  }
  
  input:focus {
    border-color: var(--accent);
  }
  
  select {
    width: 100%;
    padding: 10px 14px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-elevated);
    color: var(--text-primary);
    font-size: 14px;
    outline: none;
    cursor: pointer;
    font-family: inherit;
    appearance: none;
    background-repeat: no-repeat;
    background-position: right 14px center;
  }

  :global(:root:not(.light)) select {
    background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='12' height='12' viewBox='0 0 24 24' fill='none' stroke='%23666' stroke-width='2'%3E%3Cpolyline points='6 9 12 15 18 9'/%3E%3C/svg%3E");
  }

  :global(:root.light) select {
    background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='12' height='12' viewBox='0 0 24 24' fill='none' stroke='%23999' stroke-width='2'%3E%3Cpolyline points='6 9 12 15 18 9'/%3E%3C/svg%3E");
  }
  
  select:focus {
    border-color: var(--accent);
  }
  
  .btn-primary {
    padding: 10px 28px;
    border: none;
    border-radius: var(--radius);
    background: var(--accent);
    color: white;
    font-size: 14px;
    font-weight: 600;
    cursor: pointer;
    transition: background 0.15s, transform 0.1s;
    font-family: inherit;
  }
  
  .btn-primary:hover {
    background: var(--accent-hover);
  }
  
  .btn-primary:active {
    transform: scale(0.98);
  }
  
  .btn-primary:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
  
  .btn-secondary {
    padding: 10px 18px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-elevated);
    color: var(--text-primary);
    font-size: 14px;
    font-weight: 500;
    cursor: pointer;
    transition: background 0.15s;
    font-family: inherit;
    white-space: nowrap;
  }
  
  .btn-secondary:hover {
    background: var(--bg-hover);
  }
  
  .btn-icon {
    width: 40px;
    height: 40px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-elevated);
    color: var(--text-secondary);
    cursor: pointer;
    display: flex;
    align-items: center;
    justify-content: center;
    transition: background 0.15s;
    flex-shrink: 0;
  }
  
  .btn-icon:hover {
    background: var(--bg-hover);
  }

  .theme-selector {
    display: flex;
    gap: 8px;
  }

  .theme-btn {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    padding: 12px 16px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-elevated);
    color: var(--text-secondary);
    font-size: 14px;
    font-weight: 500;
    cursor: pointer;
    transition: all 0.15s;
    font-family: inherit;
  }

  .theme-btn:hover {
    background: var(--bg-hover);
    border-color: var(--text-tertiary);
  }

  .theme-btn.active {
    background: var(--accent-dim);
    border-color: var(--accent);
    color: var(--accent);
  }

  .theme-btn svg {
    flex-shrink: 0;
  }

  /* Toggles are <label>s inside .form-group, so this must outrank the
     `.form-group label` block style or the switch and text fall out of line. */
  .form-group .toggle-wrapper,
  .toggle-wrapper {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-bottom: 0;
    font-weight: 500;
    cursor: pointer;
    user-select: none;
    width: fit-content;
  }

  .toggle-container {
    display: inline-block;
    position: relative;
    flex-shrink: 0;
  }

  .toggle-container input[type="checkbox"] {
    position: absolute;
    opacity: 0;
    width: 0;
    height: 0;
  }

  .toggle-slider {
    display: block;
    position: relative;
    width: 48px;
    height: 26px;
    background: var(--bg-hover);
    border: 1px solid var(--border);
    border-radius: 13px;
    transition: all 0.2s;
  }

  .toggle-slider::before {
    content: '';
    position: absolute;
    width: 18px;
    height: 18px;
    left: 3px;
    top: 3px;
    background: var(--text-tertiary);
    border-radius: 50%;
    transition: all 0.2s;
  }

  .toggle-container input:checked + .toggle-slider {
    background: var(--accent-dim);
    border-color: var(--accent);
  }

  .toggle-container input:checked + .toggle-slider::before {
    transform: translateX(22px);
    background: var(--accent);
  }

  .toggle-container:hover .toggle-slider {
    border-color: var(--text-tertiary);
  }

  .toggle-label {
    font-size: 14px;
    font-weight: 500;
    color: var(--text-primary);
  }

  .btn-clear-history {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 12px;
    padding: 8px 16px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-elevated);
    color: var(--text-secondary);
    font-size: 13px;
    font-weight: 500;
    cursor: pointer;
    transition: all 0.15s;
    font-family: inherit;
  }

  .btn-clear-history:hover {
    background: var(--bg-hover);
    border-color: var(--error);
    color: var(--error);
  }

  .btn-clear-history svg {
    flex-shrink: 0;
  }

  .form-actions {
    margin-top: 32px;
  }
  
  .status-message {
    margin-top: 16px;
    padding: 10px 14px;
    border-radius: var(--radius);
    font-size: 13px;
  }
  
  .status-message.success {
    background: rgba(29, 185, 84, 0.1);
    color: var(--success);
    border: 1px solid rgba(29, 185, 84, 0.2);
  }
  
  .status-message.error {
    background: rgba(231, 76, 60, 0.1);
    color: var(--error);
    border: 1px solid rgba(231, 76, 60, 0.2);
  }
  
  .status-message.info {
    background: var(--accent-dim);
    color: var(--accent);
    border: 1px solid rgba(162, 56, 255, 0.2);
  }
</style>
