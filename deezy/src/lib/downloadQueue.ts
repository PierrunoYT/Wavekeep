import { invoke } from '@tauri-apps/api/core';
import { get } from 'svelte/store';
import {
  downloads,
  downloadHistory,
  downloadQueue,
  activeDownloads,
  pausedDownloads,
  downloadDelaySeconds,
  maxConcurrentDownloads,
  MAX_HISTORY_ENTRIES,
  type Track,
  type QueuedDownload,
  type DownloadItem,
  type QualityOption
} from './stores';
import { downloadRateLimiter } from './rateLimiter';
import { notificationManager } from './notifications';

interface DownloadResult {
  file_path: string;
  requested_quality: QualityOption;
  actual_quality: QualityOption;
  status: 'complete' | 'skipped' | 'canceled';
}

type DownloadStatus = 'downloading' | 'complete' | 'error' | 'paused' | 'resolving' | 'tagging';

const DEFAULT_PRIORITY = 0;
const HIGH_PRIORITY = 100;
const QUEUE_CHECK_INTERVAL = 1000;
const MS_PER_SECOND = 1000;

class DownloadQueueManager {
  private processing = false;
  private activeCount = 0;
  private activeTrackIds = new Set<string>();
  private canceledDownloads = new Set<string>();
  private lastStartedAt = 0;
  // Resumes requested while the download's cancellation was still running.
  private pendingResume = new Set<string>();

  async addToQueue(track: Track, priority: number = DEFAULT_PRIORITY): Promise<void> {
    const trackId = String(track.id);
    const currentDownloads = get(downloads);
    
    const state = currentDownloads.get(trackId);
    if (this.activeTrackIds.has(trackId) || ['resolving', 'downloading', 'tagging'].includes(state ?? '')) {
      console.log('Track already downloading:', trackId);
      return;
    }

    this.removeFromPausedSet(trackId);

    downloadQueue.update(queue => {
      if (this.isTrackInQueue(queue, trackId)) {
        return queue;
      }
      
      return this.sortQueueByPriority([...queue, { track, priority }]);
    });

    if (!this.processing) {
      this.processQueue();
    }
  }

  private removeFromPausedSet(trackId: string): void {
    const paused = get(pausedDownloads);
    if (paused.has(trackId)) {
      const next = new Set(paused);
      next.delete(trackId);
      pausedDownloads.set(next);
    }
  }

  private isTrackInQueue(queue: QueuedDownload[], trackId: string): boolean {
    return queue.some(item => String(item.track.id) === trackId);
  }

  private sortQueueByPriority(queue: QueuedDownload[]): QueuedDownload[] {
    return queue.sort((a, b) => b.priority - a.priority);
  }

  private async processQueue(): Promise<void> {
    if (this.processing) {
      return;
    }
    
    this.processing = true;

    try {
      while (true) {
        const queue = get(downloadQueue);
        
        if (queue.length === 0) {
          break;
        }

        // Read on every pass so a lower limit lets active downloads finish
        // and a higher one starts queued tracks right away.
        if (this.activeCount >= get(maxConcurrentDownloads)) {
          await this.waitForSlot();
          continue;
        }

        const itemIndex = queue.findIndex(item => !this.isPaused(String(item.track.id)));
        if (itemIndex < 0) {
          break;
        }

        // Wait in short steps so pausing, removing or reordering queued items
        // and changing the delay all take effect during a long pause.
        const delayMs = get(downloadDelaySeconds) * MS_PER_SECOND;
        const remainingDelay = this.lastStartedAt + delayMs - Date.now();
        if (remainingDelay > 0) {
          await new Promise(resolve => setTimeout(resolve, Math.min(remainingDelay, QUEUE_CHECK_INTERVAL)));
          continue;
        }

        const item = queue[itemIndex];
        downloadQueue.update(q => q.filter((_, index) => index !== itemIndex));
        const previousStartedAt = this.lastStartedAt;
        // Reserved now so the loop doesn't start another one at once; moved to
        // the real start once the rate limiter has let this download through.
        let startedAt = Date.now();
        this.lastStartedAt = startedAt;
        this.downloadTrack(
          item.track,
          () => {
            // A skipped track downloaded nothing, so it must not delay the next one.
            if (this.lastStartedAt === startedAt) {
              this.lastStartedAt = previousStartedAt;
            }
          },
          () => {
            if (this.lastStartedAt === startedAt) {
              startedAt = Date.now();
              this.lastStartedAt = startedAt;
            }
          }
        );
      }
    } finally {
      this.processing = false;
    }
  }

  private async waitForSlot(): Promise<void> {
    await new Promise(resolve => setTimeout(resolve, QUEUE_CHECK_INTERVAL));
  }

  private createDownloadHistoryItem(track: Track, trackId: string): DownloadItem {
    return {
      trackId,
      title: track.title,
      artist: track.artist,
      album: track.album,
      cover: track.cover_medium || track.cover_small,
      percent: 0,
      status: 'downloading',
      track: track,
      isPaused: false,
      timestamp: new Date().toISOString()
    };
  }

  private updateDownloadStatus(trackId: string, status: DownloadStatus): void {
    // Always publish a new Map: Svelte 5 ignores reassigning the same reference.
    downloads.update(d => new Map(d).set(trackId, status));
  }

  private updateHistoryItem(trackId: string, updates: Partial<DownloadItem>): void {
    downloadHistory.update(history =>
      history.map(item =>
        item.trackId === trackId ? { ...item, ...updates } : item
      )
    );
  }

  /** Drops the oldest rows beyond the cap, never one that is active, queued or paused. */
  private trimHistory(history: DownloadItem[]): { kept: DownloadItem[]; evicted: Set<string> } {
    const evicted = new Set<string>();
    if (history.length <= MAX_HISTORY_ENTRIES) return { kept: history, evicted };
    const protectedIds = new Set([
      ...this.activeTrackIds,
      ...get(pausedDownloads),
      ...get(downloadQueue).map(item => String(item.track.id))
    ]);
    let excess = history.length - MAX_HISTORY_ENTRIES;
    const kept: DownloadItem[] = [];
    for (let i = history.length - 1; i >= 0; i--) {
      const item = history[i];
      if (excess > 0 && !protectedIds.has(item.trackId)) {
        evicted.add(item.trackId);
        excess--;
      } else {
        kept.push(item);
      }
    }
    return { kept: kept.reverse(), evicted };
  }

  private forgetTracks(ids: Set<string>): void {
    if (ids.size === 0) return;
    downloads.update(items => new Map([...items].filter(([id]) => !ids.has(id))));
    pausedDownloads.update(items => new Set([...items].filter(id => !ids.has(id))));
    for (const id of ids) this.canceledDownloads.delete(id);
  }

  private addToHistory(track: Track, trackId: string): void {
    let evicted = new Set<string>();
    downloadHistory.update(history => {
      const existing = history.find(item => item.trackId === trackId);
      
      if (!existing) {
        // Newest first, so the oldest rows are dropped once the backend's
        // limit is reached; otherwise every later save would be rejected.
        const trimmed = this.trimHistory([this.createDownloadHistoryItem(track, trackId), ...history]);
        evicted = trimmed.evicted;
        return trimmed.kept;
      }
      
      return history.map(item =>
        item.trackId === trackId
          ? { 
              ...item, 
              status: 'downloading', 
              percent: 0, 
              isPaused: false, 
              errorMsg: undefined, 
              skipped: undefined,
              timestamp: new Date().toISOString() 
            }
          : item
      );
    });
    this.forgetTracks(evicted);
  }

  /** Runs a resume that was asked for while the download was still being cancelled. */
  private settleCancelled(trackId: string): void {
    if (this.pendingResume.delete(trackId)) {
      queueMicrotask(() => this.resumeDownload(trackId));
    }
  }

  private async downloadTrack(track: Track, onSkipped: () => void, onStarted: () => void): Promise<void> {
    const trackId = String(track.id);
    
    if (this.isPaused(trackId)) {
      console.log('Track is paused, skipping:', trackId);
      return;
    }

    // Increment before try so the finally block only decrements when we incremented.
    this.incrementActiveCount(trackId);
    let didIncrement = true;
    this.addToHistory(track, trackId);
    this.updateDownloadStatus(trackId, 'downloading');

    try {
      await downloadRateLimiter.throttle();

      if (this.isPaused(trackId)) {
        console.log('Track was paused during rate limiting, aborting:', trackId);
        didIncrement = false;
        this.decrementActiveCount(trackId);
        this.settleCancelled(trackId);
        return;
      }
      onStarted();

      const result = await invoke<DownloadResult>('download_track', { trackId });

      if (result.status === 'canceled') {
        this.canceledDownloads.add(trackId);
        this.updateHistoryItem(trackId, {
          status: 'paused',
          isPaused: true
        });
        this.updateDownloadStatus(trackId, 'paused');
        didIncrement = false;
        this.decrementActiveCount(trackId);
        this.settleCancelled(trackId);
        return;
      }

      console.log('Download completed:', result.file_path);
      this.canceledDownloads.delete(trackId);
      this.removeFromPausedSet(trackId);
      
      const skipped = result.status === 'skipped';
      this.updateDownloadStatus(trackId, 'complete');
      this.updateHistoryItem(trackId, {
        percent: 100,
        status: 'complete',
        isPaused: false,
        filePath: result.file_path,
        // The quality of a file that was already on disk is unknown.
        requestedQuality: skipped ? undefined : result.requested_quality,
        actualQuality: skipped ? undefined : result.actual_quality,
        skipped
      });

      if (skipped) {
        onSkipped();
        return;
      }

      void notificationManager.notifyDownloadComplete(track.title, track.artist).catch(err => {
        console.error('Download notification failed:', err);
      });
    } catch (err) {
      if (this.isPaused(trackId)) {
        console.log('Download was paused:', trackId);
        didIncrement = false;
        this.decrementActiveCount(trackId);
        this.settleCancelled(trackId);
        return;
      }

      console.error('Download failed:', err);
      
      this.updateDownloadStatus(trackId, 'error');
      this.updateHistoryItem(trackId, {
        status: 'error',
        errorMsg: String(err),
        isPaused: false
      });

      void notificationManager.notifyDownloadError(track.title, track.artist, String(err)).catch(notificationError => {
        console.error('Download error notification failed:', notificationError);
      });
    } finally {
      if (didIncrement) {
        this.decrementActiveCount(trackId);
      }

      if (!this.processing && get(downloadQueue).length > 0) {
        this.processQueue();
      }
    }
  }

  private incrementActiveCount(trackId: string): void {
    this.activeCount++;
    this.activeTrackIds.add(trackId);
    activeDownloads.set(this.activeCount);
  }

  private decrementActiveCount(trackId: string): void {
    this.activeTrackIds.delete(trackId);
    this.activeCount--;
    activeDownloads.set(this.activeCount);
  }

  async pauseDownload(trackId: string): Promise<void> {
    if (get(downloads).get(trackId) === 'complete') return;
    const queuedItem = get(downloadQueue).find(item => String(item.track.id) === trackId);
    const wasActive = this.activeTrackIds.has(trackId);
    if (!wasActive && !queuedItem) return;

    this.pendingResume.delete(trackId);
    pausedDownloads.update(paused => new Set(paused).add(trackId));

    if (queuedItem) {
      this.addToHistory(queuedItem.track, trackId);
    }

    const previousStatus = get(downloads).get(trackId) as DownloadStatus | undefined;
    this.updateHistoryItem(trackId, { status: 'paused', isPaused: true });
    this.updateDownloadStatus(trackId, 'paused');

    if (wasActive) {
      try {
        await invoke<boolean>('cancel_download', { trackId });
      } catch (error) {
        console.error('Failed to cancel active download:', error);
        if (this.activeTrackIds.has(trackId) && this.isPaused(trackId)) {
          this.removeFromPausedSet(trackId);
          const status = previousStatus ?? 'downloading';
          this.updateHistoryItem(trackId, { status, isPaused: false });
          this.updateDownloadStatus(trackId, status);
        }
      }
    }
  }

  resumeDownload(trackId: string): void {
    if (this.activeTrackIds.has(trackId)) {
      // Still being cancelled: resume as soon as it has stopped.
      if (this.isPaused(trackId)) this.pendingResume.add(trackId);
      return;
    }

    const history = get(downloadHistory);
    const item = history.find(h => h.trackId === trackId);
    const isQueuedPaused = get(downloadQueue).some(q => String(q.track.id) === trackId);
    const canResume = this.canceledDownloads.has(trackId) || isQueuedPaused || item?.status === 'paused';
    if (!canResume) {
      return;
    }

    pausedDownloads.update(paused => {
      const next = new Set(paused);
      next.delete(trackId);
      return next;
    });

    if (!item?.track) return;
    this.canceledDownloads.delete(trackId);

    this.updateHistoryItem(trackId, {
      status: 'downloading',
      percent: 0,
      isPaused: false,
      errorMsg: undefined
    });

    downloads.update(d => {
      const next = new Map(d);
      next.delete(trackId);
      return next;
    });

    this.addToQueue(item.track, HIGH_PRIORITY);
  }

  isPaused(trackId: string): boolean {
    return get(pausedDownloads).has(trackId);
  }

  clearQueue(): void {
    downloadQueue.set([]);
  }

  clearHistory(): void {
    const retainedIds = new Set([
      ...this.activeTrackIds,
      ...get(downloadQueue).map(item => String(item.track.id))
    ]);
    downloadHistory.update(history => history.filter(item => retainedIds.has(item.trackId)));
    downloads.update(items => new Map([...items].filter(([id]) => retainedIds.has(id))));
    pausedDownloads.update(items => new Set([...items].filter(id => retainedIds.has(id))));
    this.canceledDownloads = new Set([...this.canceledDownloads].filter(id => retainedIds.has(id)));
  }

  async prepareForExit(): Promise<void> {
    this.clearQueue();
    const activeTrackIds = this.getActiveTrackIds();
    await Promise.all(activeTrackIds.map(trackId => this.pauseDownload(trackId)));

    const deadline = Date.now() + 5000;
    while (this.activeCount > 0 && Date.now() < deadline) {
      await new Promise(resolve => setTimeout(resolve, 50));
    }
  }

  getQueueLength(): number {
    return get(downloadQueue).length;
  }

  /**
   * Applies a drag-and-drop order, given as track IDs, to the queue as it is
   * now: a track that started meanwhile stays gone and one queued meanwhile
   * stays queued (after the reordered ones).
   */
  reorderQueue(orderedIds: string[]): void {
    downloadQueue.update(queue => {
      const byId = new Map(queue.map(item => [String(item.track.id), item]));
      const ordered: QueuedDownload[] = [];
      for (const id of orderedIds) {
        const item = byId.get(id);
        if (item) {
          ordered.push(item);
          byId.delete(id);
        }
      }
      return [...ordered, ...byId.values()];
    });
  }

  removeFromQueue(trackId: string): void {
    downloadQueue.update(queue =>
      queue.filter(item => String(item.track.id) !== trackId)
    );

    // A resumed or retried track already has a history row marked
    // "downloading". Return it to paused so it isn't stuck at 0% and can be
    // resumed again.
    if (this.activeTrackIds.has(trackId)) return;
    const row = get(downloadHistory).find(item => item.trackId === trackId);
    if (row && row.status !== 'complete') {
      pausedDownloads.update(paused => new Set(paused).add(trackId));
      this.updateHistoryItem(trackId, { status: 'paused', isPaused: true });
      this.updateDownloadStatus(trackId, 'paused');
    }
  }

  getActiveTrackIds(): string[] {
    return Array.from(this.activeTrackIds);
  }

  getActiveCount(): number {
    return this.activeCount;
  }

  isProcessing(): boolean {
    return this.processing;
  }
}

export const downloadQueueManager = new DownloadQueueManager();
