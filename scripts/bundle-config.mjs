#!/usr/bin/env node
// Prints what an installer build adds to tauri.conf.json: the packaged worker, the updater's address and key, and the
// command that signs on Windows. Both workflows and the Linux builder use it, so they cannot drift apart (ADR-0087).
import { pathToFileURL } from 'node:url';

export function bundleConfig(env) {
  const { TAURI_UPDATER_PUBKEY: pubkey, TAURI_UPDATER_ENDPOINT: endpoint, WINDOWS_SIGN_COMMAND: signCommand } = env;
  if (!pubkey) throw new Error('TAURI_UPDATER_PUBKEY is missing');
  if (!endpoint?.startsWith('https://')) throw new Error('TAURI_UPDATER_ENDPOINT is missing or not https');
  const config = {
    bundle: {
      // The updater reads the .sig files that only the release's own key can write.
      createUpdaterArtifacts: Boolean(env.TAURI_SIGNING_PRIVATE_KEY),
      resources: {
        'resources/kotev-worker': 'kotev-worker',
        'resources/THIRD-PARTY-NOTICES.txt': 'THIRD-PARTY-NOTICES.txt',
      },
    },
    plugins: { updater: { pubkey, endpoints: [endpoint] } },
  };
  if (signCommand) config.bundle.windows = { signCommand };
  return config;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  try {
    process.stdout.write(JSON.stringify(bundleConfig(process.env)));
  } catch (error) {
    console.error(`bundle-config: ${error.message}`);
    process.exit(1);
  }
}
