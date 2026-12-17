import { writable, type Writable } from 'svelte/store';

export type DownloadStatus = 'downloading' | 'complete' | 'error' | 'paused' | 'resolving' | 'tagging';
export type Theme = 'light' | 'dark' | 'system' | 'custom';
export type QualityOption =
  | 'MP3_128'
  | 'MP3_320'
  | 'FLAC'
  | 'SPOTIFY_96'
  | 'SPOTIFY_160'
  | 'SPOTIFY_256'
  | 'SPOTIFY_320'
  | 'SPOTIFY_AAC'
  | 'SOUNDCLOUD'
  | `SOUNDCLOUD_${string}`
  | 'YOUTUBE'
  | `YOUTUBE_${string}`;
export type SpotifyQuality = 'normal' | 'high' | 'very-high' | 'lossless';
export type FolderStructure = 'flat' | 'artist_track' | 'artist_album_track' | 'album_track' | 'custom';

export interface AppSettings {
  arl: string;
  output_dir: string;
  quality: QualityOption;
  folder_structure: FolderStructure;
  custom_folder_template: string;
  theme: Theme | null;
  custom_theme: string | null;
  search_history: string[];
  enable_search_history: boolean;
  log_track_details: boolean;
  notifications_enabled: boolean;
  locale: string;
  close_to_tray: boolean;
  skip_existing_files: boolean;
  download_delay_seconds: number;
  download_speed_limit_kbps: number;
  max_concurrent_downloads: number;
  spotify_enabled: boolean;
  spotify_quality: SpotifyQuality;
  spotify_device_id?: string;
  spotify_client_id?: string;
  soundcloud_cdm_path?: string;
}

export interface ArlStorageStatus {
  storage: 'keyring' | 'plain_file' | null;
  reason: string | null;
}

export interface TrayStatusUpdate extends Record<string, unknown> {
  downloadsActive: boolean;
  downloadsPaused: boolean;
}

export interface TrayTooltipUpdate extends Record<string, unknown> {
  tooltip: string;
}

export interface UserInfo {
  id: number;
  name: string;
  image: string | null;
  is_free_account?: boolean;
}

export interface Track {
  /** Deezer IDs are numeric; Spotify IDs are `spotify:<base62>`, SoundCloud IDs `soundcloud:<digits>`, YouTube IDs `youtube:<11-char>`. */
  id: number | string;
  title: string;
  artist: string;
  artist_id: number | string;
  album: string;
  duration: number;
  cover_small: string;
  cover_medium: string;
  preview?: string;
  provider?: 'deezer' | 'spotify' | 'soundcloud' | 'youtube';
}

export interface DownloadItem {
  trackId: string;
  title: string;
  artist: string;
  album: string;
  cover: string;
  percent: number;
  status: DownloadStatus;
  errorMsg?: string;
  track?: Track;
  isPaused?: boolean;
  timestamp?: string;
  filePath?: string;
  requestedQuality?: QualityOption;
  actualQuality?: QualityOption;
  /** The file was already on disk, so nothing was downloaded. */
  skipped?: boolean;
}

export interface QueuedDownload {
  track: Track;
  priority: number;
}

export interface AudioPlayerState {
  currentTrack: Track | null;
  isPlaying: boolean;
  currentTime: number;
  duration: number;
  volume: number;
}

export const DEFAULT_MAX_CONCURRENT_DOWNLOADS = 3;
/** Matches MAX_CONCURRENT_DOWNLOADS in settings.rs, which rejects larger values. */
export const MAX_CONCURRENT_DOWNLOADS_LIMIT = 10;
/** Matches MAX_HISTORY_ENTRIES in commands/history.rs, which rejects larger saves. */
export const MAX_HISTORY_ENTRIES = 10_000;
export const DEFAULT_VOLUME = 0.7;
export const DEFAULT_THEME: Theme = 'dark';
export const DEFAULT_LOCALE = 'en';

export const loggedIn: Writable<boolean> = writable(false);
export const spotifyConnected: Writable<boolean> = writable(false);
export const spotifyUserName: Writable<string | null> = writable(null);
export const userInfo: Writable<UserInfo | null> = writable(null);
export const downloads: Writable<Map<string, string>> = writable(new Map());
export const activeDownloads: Writable<number> = writable(0);
export const downloadHistory: Writable<DownloadItem[]> = writable([]);
export const downloadQueue: Writable<QueuedDownload[]> = writable([]);
export const pausedDownloads: Writable<Set<string>> = writable(new Set());

export const theme: Writable<Theme> = writable(DEFAULT_THEME);
export const notificationsEnabled: Writable<boolean> = writable(false);
/** Minimum pause between the start of consecutive downloads, mirrored from settings. */
export const downloadDelaySeconds: Writable<number> = writable(0);
/** How many tracks may download at the same time, mirrored from settings. */
export const maxConcurrentDownloads: Writable<number> = writable(DEFAULT_MAX_CONCURRENT_DOWNLOADS);
export const searchHistory: Writable<string[]> = writable([]);
export const currentLocale: Writable<string> = writable(DEFAULT_LOCALE);
export const settingsArlDraft: Writable<string> = writable('');

export const audioPlayer: Writable<AudioPlayerState> = writable({
  currentTrack: null,
  isPlaying: false,
  currentTime: 0,
  duration: 0,
  volume: DEFAULT_VOLUME,
});
