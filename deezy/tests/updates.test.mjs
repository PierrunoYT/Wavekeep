import assert from 'node:assert/strict';
import test from 'node:test';
import { derived, get, writable } from 'svelte/store';
import { deferred, loadModule } from './helpers.mjs';

function setup(invoke) {
  const activeDownloads = writable(0);
  const downloadQueue = writable([]);
  const api = loadModule('../src/lib/updates.ts', {
    '@tauri-apps/api/core': { invoke }, 'svelte/store': { derived, get, writable },
    './stores': { activeDownloads, downloadQueue }
  });
  return { ...api, activeDownloads, downloadQueue };
}

test('a manual-only release cannot be downloaded or installed via the updater', async () => {
  const calls = [];
  const result = deferred();
  const api = setup(command => { calls.push(command); return result.promise; });
  const check = api.checkForUpdate();
  await api.checkForUpdate();
  result.resolve({ version: '1.0.0', canInstall: false });
  await check;
  assert.equal(get(api.updateState).phase, 'manual');
  await api.downloadUpdate();
  await api.installUpdate(async () => true);
  assert.deepEqual(calls, ['check_for_update']);
});

test('verification failure never enables installation and a new check can recover', async () => {
  const calls = [];
  let current = false;
  const api = setup(async command => {
    calls.push(command);
    if (command === 'check_for_update') return current ? null : { version: '1.2.0', canInstall: true };
    throw new Error('invalid signature');
  });
  await api.checkForUpdate();
  await api.downloadUpdate();
  await api.installUpdate(async () => true);
  assert.equal(get(api.updateState).phase, 'failed');
  assert.deepEqual(calls, ['check_for_update', 'download_update']);
  current = true;
  await api.checkForUpdate();
  assert.equal(get(api.updateState).phase, 'current');
});

test('restart waits for idle downloads and successful history persistence, including races', async () => {
  const installs = [];
  const api = setup(async (command, args) => {
    if (command === 'check_for_update') return { version: '1.2.3', canInstall: true };
    if (command === 'install_update') installs.push(args.version);
  });
  await api.checkForUpdate();
  await api.downloadUpdate();
  api.activeDownloads.set(1);
  await api.installUpdate(async () => true);
  api.activeDownloads.set(0);
  const save = deferred();
  const installing = api.installUpdate(() => save.promise);
  api.downloadQueue.set([{}]);
  save.resolve(true);
  await installing;
  api.downloadQueue.set([]);
  await api.installUpdate(async () => false);
  assert.equal(get(api.updateState).phase, 'saveFailed');
  assert.deepEqual(installs, []);
  await api.installUpdate(async () => true);
  assert.deepEqual(installs, ['1.2.3']);
});
