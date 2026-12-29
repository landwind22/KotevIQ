import assert from 'node:assert/strict';
import { test } from 'node:test';
import { bundleConfig } from './bundle-config.mjs';

const TRIAL = { TAURI_UPDATER_PUBKEY: 'a key', TAURI_UPDATER_ENDPOINT: 'https://trial.invalid/' };

test('a build without the signing key makes no updater files', () => {
  const config = bundleConfig(TRIAL);
  assert.equal(config.bundle.createUpdaterArtifacts, false);
  assert.deepEqual(config.bundle.resources, {
    'resources/kotev-worker': 'kotev-worker',
    'resources/THIRD-PARTY-NOTICES.txt': 'THIRD-PARTY-NOTICES.txt',
  });
  assert.deepEqual(config.plugins.updater, { pubkey: 'a key', endpoints: ['https://trial.invalid/'] });
  assert.equal('windows' in config.bundle, false);
});

test('a release makes them, and signs on Windows when there is a command for it', () => {
  const config = bundleConfig({ ...TRIAL, TAURI_SIGNING_PRIVATE_KEY: 'secret', WINDOWS_SIGN_COMMAND: 'sign %1' });
  assert.equal(config.bundle.createUpdaterArtifacts, true);
  assert.deepEqual(config.bundle.windows, { signCommand: 'sign %1' });
  assert.equal(JSON.stringify(config).includes('secret'), false);
});

test('an empty key or an address without https is refused', () => {
  assert.throws(() => bundleConfig({ ...TRIAL, TAURI_UPDATER_PUBKEY: '' }), /PUBKEY/);
  assert.throws(() => bundleConfig({ ...TRIAL, TAURI_UPDATER_ENDPOINT: 'http://updates.example/' }), /https/);
});
