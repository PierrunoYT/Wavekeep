<script lang="ts">
  import '../app.css';
  import { onMount, onDestroy, setContext } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { get } from 'svelte/store';
  import {
    loggedIn,
    spotifyConnected,
    spotifyUserName,
    userInfo,
    downloads,
    downloadHistory,
    pausedDownloads,
    theme, 
    currentLocale, 
    type UserInfo, 
    type DownloadItem,
    type DownloadStatus,
    notificationsEnabled,
    downloadDelaySeconds,
    maxConcurrentDownloads,
    DEFAULT_MAX_CONCURRENT_DOWNLOADS,
    DEFAULT_THEME,
    type Theme,
    type AppSettings
  } from '$lib/stores';
  import { initI18n } from '$lib/i18n';
  import { locale as i18nLocale, _ as translate } from 'svelte-i18n';
  import { trayManager } from '$lib/tray';
  import { downloadQueueManager } from '$lib/downloadQueue';
  import { recoverDownloadHistory } from '$lib/downloadHistory';
  import { notificationManager } from '$lib/notifications';
  import { installErrorLogging } from '$lib/logger';
  import { isSafeThemeColor } from '$lib/themeColors';

  let { children } = $props();
  
  const MIN_SPLASH_MS = 2200;
  const HISTORY_SAVE_DELAY = 2000;
  
  let appInitialized = $state(false);
  let uiVisible = $state(false);

  interface DownloadProgressEvent {
    track_id: string;
    title: string;
    percent: number;
    status: DownloadStatus;
  }

  interface TagErrorEvent {
    track_id: string;
    error: string;
  }

  interface CustomThemeData {
    name: string;
    colors: Record<string, string>;
  }

  const CSS_VARIABLES = [
    'bg-darkest', 'bg-dark', 'bg-surface', 'bg-elevated', 'bg-hover',
    'accent', 'accent-hover', 'accent-dim',
    'text-primary', 'text-secondary', 'text-tertiary',
    'success', 'error', 'warning', 'border'
  ] as const;

  function applySystemTheme(): void {
    const root = document.documentElement;
    const prefersDark = window.matchMedia('(prefers-color-scheme: dark)').matches;
    root.classList.toggle('light', !prefersDark);
  }

  function applyCustomThemeColors(colors: Record<string, string>): void {
    const root = document.documentElement;
    CSS_VARIABLES.forEach(variable => {
      const value = colors[variable] || colors[variable.replace(/-/g, '_')];
      if (isSafeThemeColor(value)) {
        root.style.setProperty(`--${variable}`, value);
      } else if (value) {
        console.warn(`Ignored invalid custom theme color for --${variable}`);
      }
    });
    root.classList.remove('light');
  }

  let themeGeneration = 0;

  async function loadAndApplyCustomTheme(generation: number): Promise<void> {
    try {
      const settings = await invoke<AppSettings>('get_settings');
      if (!settings.custom_theme) return;

      const themeData = await invoke<CustomThemeData>('load_custom_theme', { 
        themeName: settings.custom_theme 
      });
      
      if (generation === themeGeneration) applyCustomThemeColors(themeData.colors);
    } catch (err) {
      console.error('Failed to load custom theme:', err);
      if (generation === themeGeneration) document.documentElement.classList.remove('light');
    }
  }

  async function applyTheme(themeValue: Theme): Promise<void> {
    const generation = ++themeGeneration;
    CSS_VARIABLES.forEach(variable => document.documentElement.style.removeProperty(`--${variable}`));
    if (themeValue === 'system') {
      applySystemTheme();
    } else if (themeValue === 'custom') {
      await loadAndApplyCustomTheme(generation);
    } else {
      const root = document.documentElement;
      root.classList.toggle('light', themeValue === 'light');
    }
  }
  
  let unlistenProgress: UnlistenFn | undefined;
  let unlistenTagError: UnlistenFn | undefined;
  let unlistenExitRequested: UnlistenFn | undefined;
  let saveHistoryTimeout: ReturnType<typeof setTimeout> | undefined;
  let pendingHistory: DownloadItem[] | undefined;
  let historySavePromise: Promise<void> | undefined;
  let exitInProgress = false;
  let mediaQuery: MediaQueryList | undefined;
  let systemThemeChangeHandler: (() => void) | undefined;

  async function loadDownloadHistory(): Promise<void> {
    try {
      const history = await invoke<DownloadItem[]>('load_download_history');
      if (history.length > 0) {
        const recovered = recoverDownloadHistory(history);
        downloadHistory.set(recovered);
        downloads.set(new Map(recovered.map(item => [item.trackId, item.status])));
        pausedDownloads.set(new Set(recovered.filter(item => item.status === 'paused').map(item => item.trackId)));
      }
    } catch (err) {
      console.error('Failed to load download history:', err);
    }
  }

  async function initializeApp(): Promise<void> {
    const splashStartedAt = Date.now();

    await loadDownloadHistory();

    try {
      const settings = await invoke<AppSettings>('get_settings');
      
      const notificationsOn = settings.notifications_enabled ?? true;
      notificationsEnabled.set(notificationsOn);
      notificationManager.setEnabled(notificationsOn);

      downloadDelaySeconds.set(settings.download_delay_seconds ?? 0);
      maxConcurrentDownloads.set(settings.max_concurrent_downloads ?? DEFAULT_MAX_CONCURRENT_DOWNLOADS);

      const savedLocale = settings.locale || 'en';
      await initI18n(savedLocale);
      currentLocale.set(savedLocale);
      
      const themeValue = settings.theme || DEFAULT_THEME;
      theme.set(themeValue);
      await applyTheme(themeValue);
      
      try {
        const user = await invoke<UserInfo | null>('auto_login');
        if (user) {
          loggedIn.set(true);
          userInfo.set(user);
        }
      } catch (err) {
        console.error('Auto-login failed:', err);
      }

      // Spotify is independent of the Deezer session, so this must not block
      // the splash screen or fail app startup.
      void invoke<{ connected: boolean; name: string | null }>('spotify_status')
        .then(status => {
          spotifyConnected.set(status.connected);
          spotifyUserName.set(status.name ?? null);
        })
        .catch(err => console.error('Spotify status failed:', err));
    } catch (err) {
      console.error('Failed to load settings:', err);
      notificationsEnabled.set(false);
      notificationManager.setEnabled(false);
      await initI18n('en');
      currentLocale.set('en');
      theme.set(DEFAULT_THEME);
      await applyTheme(DEFAULT_THEME);
    } finally {
      await ensureMinimumSplashTime(splashStartedAt);
      appInitialized = true;
      requestAnimationFrame(() => {
        uiVisible = true;
      });
    }
  }

  async function ensureMinimumSplashTime(startTime: number): Promise<void> {
    const elapsed = Date.now() - startTime;
    const remaining = Math.max(0, MIN_SPLASH_MS - elapsed);
    if (remaining > 0) {
      await new Promise(resolve => setTimeout(resolve, remaining));
    }
  }

  async function persistPendingDownloadHistory(): Promise<void> {
    while (pendingHistory) {
      const history = pendingHistory;
      pendingHistory = undefined;
      const toSave = recoverDownloadHistory(history);

      try {
        await invoke('save_download_history', { history: toSave });
      } catch (err) {
        console.error('Failed to save download history:', err);
        // Keep it for the next change, unless a newer snapshot already came in.
        // Stop here: retrying at once would fail the same way in a loop.
        pendingHistory ??= history;
        break;
      }
    }
  }

  function startHistorySave(): Promise<void> {
    if (!historySavePromise) {
      historySavePromise = persistPendingDownloadHistory().finally(() => {
        historySavePromise = undefined;
      });
    }

    return historySavePromise;
  }

  function saveDownloadHistory(history: DownloadItem[]): void {
    pendingHistory = history;

    // Don't restart a pending timer: progress events arrive per chunk, and
    // restarting would postpone the save until all downloads go quiet.
    // The timer saves whatever pendingHistory holds when it fires.
    if (saveHistoryTimeout) return;

    saveHistoryTimeout = setTimeout(() => {
      saveHistoryTimeout = undefined;
      void startHistorySave();
    }, HISTORY_SAVE_DELAY);
  }

  async function flushDownloadHistory(): Promise<void> {
    if (saveHistoryTimeout) {
      clearTimeout(saveHistoryTimeout);
      saveHistoryTimeout = undefined;
    }

    await startHistorySave();
  }

  // Windows installers can terminate the process without a normal exit event.
  setContext('prepareUpdate', async () => {
    await flushDownloadHistory();
    return !exitInProgress && !pendingHistory;
  });

  async function handleExitRequested(): Promise<void> {
    if (exitInProgress) return;
    exitInProgress = true;

    await downloadQueueManager.prepareForExit();
    await flushDownloadHistory();
    await invoke('exit_app');
  }

  function handleDownloadProgress(event: DownloadProgressEvent): void {
    const { track_id, title, percent, status } = event;

    // A late event of a download that was just paused must not undo the pause.
    if (get(pausedDownloads).has(track_id)) return;

    downloads.update(d => new Map(d).set(track_id, status));

    downloadHistory.update(history => {
      const idx = history.findIndex(item => item.trackId === track_id);
      if (idx >= 0) {
        return history.map((item, i) =>
          i === idx ? { ...item, title, percent, status } : item
        );
      }
      return history;
    });
  }

  function setupSystemThemeListener(): void {
    mediaQuery = window.matchMedia('(prefers-color-scheme: dark)');
    systemThemeChangeHandler = () => {
      theme.update(t => {
        if (t === 'system') {
          applyTheme('system');
        }
        return t;
      });
    };
    mediaQuery.addEventListener('change', systemThemeChangeHandler);
  }

  onMount(() => {
    // First, so errors during startup reach the local log too.
    const uninstallErrorLogging = installErrorLogging(window);
    let disposed = false;
    let unsubscribeTheme = () => {};
    let unsubscribeLocale = () => {};
    let unsubscribeTrayLabels = () => {};
    let unsubscribeHistory = () => {};

    void (async () => {
      try {
        unlistenExitRequested = await listen('app-exit-requested', () => {
          void handleExitRequested().catch(err => {
            exitInProgress = false;
            console.error('Failed to exit cleanly:', err);
          });
        });
        if (disposed) { unlistenExitRequested(); return; }
      } catch (err) {
        // The backend's exit fallback still closes the app; don't block startup.
        console.error('Could not listen for exit requests:', err);
      }

      await initializeApp();
      if (disposed) return;
      
      await trayManager.init().catch(err => {
        console.error('Failed to initialize tray manager:', err);
      });
      if (disposed) return;
      
      unsubscribeTheme = theme.subscribe(applyTheme);
      unsubscribeLocale = currentLocale.subscribe(newLocale => {
        i18nLocale.set(newLocale);
      });
      // The tray menu is built in Rust; send it the texts for each language.
      unsubscribeTrayLabels = translate.subscribe(t => {
        const labels = {
          showHide: t('tray.showHide'),
          idle: t('tray.idle'),
          active: t('tray.active'),
          pause: t('tray.pause'),
          resume: t('tray.resume'),
          quit: t('tray.quit')
        };
        // Until the dictionary has loaded, keys come back unchanged.
        if (labels.quit === 'tray.quit') return;
        void invoke('set_tray_labels', { labels }).catch(err => {
          console.warn('Could not translate the tray menu:', err);
        });
      });

      setupSystemThemeListener();

      let skipFirst = true;
      unsubscribeHistory = downloadHistory.subscribe((history) => {
        if (skipFirst) {
          skipFirst = false;
          return;
        }
        saveDownloadHistory(history);
      });

      unlistenProgress = await listen<DownloadProgressEvent>('download-progress', (event) => {
        handleDownloadProgress(event.payload);
      });
      if (disposed) { unlistenProgress(); return; }

      unlistenTagError = await listen<TagErrorEvent>('tag-writing-error', (event) => {
        const { track_id, error } = event.payload;
        downloadHistory.update(history =>
          history.map(item =>
            item.trackId === track_id
              ? { ...item, errorMsg: get(translate)('warnings.tagsNotWritten', { values: { error } }) }
              : item
          )
        );
      });
      if (disposed) unlistenTagError();
    })();

    return () => {
      disposed = true;
      uninstallErrorLogging();
      themeGeneration++;
      trayManager.destroy();
      unlistenProgress?.();
      unlistenTagError?.();
      unlistenExitRequested?.();
      unsubscribeHistory();
      unsubscribeTheme();
      unsubscribeLocale();
      unsubscribeTrayLabels();
      if (mediaQuery && systemThemeChangeHandler) {
        mediaQuery.removeEventListener('change', systemThemeChangeHandler);
      }
      if (saveHistoryTimeout) clearTimeout(saveHistoryTimeout);
    };
  });

  onDestroy(() => {
    if (saveHistoryTimeout) {
      clearTimeout(saveHistoryTimeout);
    }
  });
</script>

{#if appInitialized}
  <div class="app-shell" class:visible={uiVisible}>
    {@render children()}
  </div>
{:else}
  <div class="startup-splash" aria-live="polite" aria-busy="true">
    <img class="startup-logo" src="/wavekeep.svg" alt="Wavekeep logo" />
    <div class="startup-loading">
      <span class="spinner" aria-hidden="true"></span>
      <span>Loading Wavekeep...</span>
    </div>
  </div>
{/if}

<style>
  .app-shell {
    opacity: 0;
    transition: opacity 380ms ease;
  }

  .app-shell.visible {
    opacity: 1;
  }

  .startup-splash {
    min-height: 100vh;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 18px;
    background: var(--bg-dark);
    color: var(--text-secondary);
  }

  .startup-logo {
    width: 120px;
    height: 120px;
    object-fit: contain;
    filter: drop-shadow(0 6px 24px rgba(162, 56, 255, 0.25));
  }

  .startup-loading {
    display: inline-flex;
    align-items: center;
    gap: 10px;
    font-size: 14px;
  }
</style>
