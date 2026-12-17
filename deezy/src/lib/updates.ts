import { invoke } from '@tauri-apps/api/core';
import { derived, get, writable } from 'svelte/store';
import { activeDownloads, downloadQueue } from './stores';

type UpdateState =
  | { phase: 'idle' | 'checking' | 'current' | 'failed' | 'openFailed'; version?: never }
  | { phase: 'available' | 'manual' | 'downloading' | 'ready' | 'installing' | 'saveFailed'; version: string };

// Keep the staged version and operation alive when switching away from Settings.
export const updateState = writable<UpdateState>({ phase: 'idle' });

export async function checkForUpdate(): Promise<void> {
  if (!['idle', 'current', 'failed', 'manual', 'openFailed'].includes(get(updateState).phase)) return;
  updateState.set({ phase: 'checking' });
  try {
    const release = await invoke<{ version: string; canInstall: boolean } | null>('check_for_update');
    if (!release) updateState.set({ phase: 'current' });
    else updateState.set({ phase: release.canInstall ? 'available' : 'manual', version: release.version });
  } catch {
    updateState.set({ phase: 'failed' });
  }
}

export async function downloadUpdate(): Promise<void> {
  const { phase, version } = get(updateState);
  if (phase !== 'available') return;
  updateState.set({ phase: 'downloading', version });
  try {
    await invoke('download_update', { version });
    updateState.set({ phase: 'ready', version });
  } catch {
    updateState.set({ phase: 'failed' });
  }
}

export const updateBlocked = derived([activeDownloads, downloadQueue],
  ([active, queued]) => active > 0 || queued.length > 0);

export async function installUpdate(flush: () => Promise<boolean>): Promise<void> {
  const { phase, version } = get(updateState);
  if ((phase !== 'ready' && phase !== 'saveFailed') || get(updateBlocked)) return;
  updateState.set({ phase: 'installing', version });
  try {
    if (!await flush()) {
      updateState.set({ phase: 'saveFailed', version });
      return;
    }
    if (get(updateBlocked)) {
      updateState.set({ phase: 'ready', version });
      return;
    }
    await invoke('install_update', { version });
  } catch {
    updateState.set({ phase: 'failed' });
  }
}

export async function openUpdatePage(): Promise<void> {
  const before = get(updateState);
  try {
    await invoke('open_update_page');
  } catch {
    if (get(updateState) === before) updateState.set({ phase: 'openFailed' });
  }
}
