import assert from 'node:assert/strict';
import { test } from 'node:test';
import { problems } from './check-release.mjs';

const GOOD = {
  caller: 'jobs:\n  build:\n    uses: ./x.yml\n    secrets:\n      KEY: ${{ secrets.KEY }}\n  sign:\n    env:\n      OTHER: a\n    steps:\n      - with:\n          name: linux-deb\n      - run: echo dist/*.deb\n',
  build: 'on:\n  workflow_call:\n    secrets:\n      KEY:\n        required: true\njobs:\n  a:\n    env:\n      KEY: ${{ secrets.KEY }}\n',
  builder: 'FROM x\nARG TAURI_CLI_VERSION=2.13.1\n',
  packageJson: '{"dependencies":{"@tauri-apps/api":"2.13.0"},"devDependencies":{"@tauri-apps/cli":"2.13.1"}}',
  cargoLock: '[[package]]\nname = "tauri"\nversion = "2.13.1"\n',
  metainfo: '<component><releases><release version="0.1.0" date="2026-12-31"/></releases></component>\n',
  tauriVersion: '0.1.0',
};
const found = (change) => problems({ ...GOOD, ...change });

test('a build that gets every secret and has matching versions passes', () => {
  assert.deepEqual(found({}), []);
});

test('a secret that release.yml does not pass is named, also when another job has the same name', () => {
  const caller = GOOD.caller.replace('      KEY: ${{ secrets.KEY }}\n', '').replace('OTHER: a', 'KEY: a');
  assert.deepEqual(found({ caller }), ['release.yml does not pass KEY to release-build.yml']);
  assert.equal(found({ caller: 'jobs:\n  build:\n    uses: ./x.yml\n' }).length, 3);
});

test('a comment behind the key `secrets:` hides nothing', () => {
  const caller = GOOD.caller.replace('    secrets:', '    secrets: # one line for each');
  assert.deepEqual(found({ caller }), []);
});

test('a secret is found in each way that an expression can read it', () => {
  for (const read of ["${{ secrets['NEW'] }}", '${{secrets.NEW}}', "${{ github.ref == 'x' && secrets.NEW || '' }}"]) {
    const build = GOOD.build.replace('${{ secrets.KEY }}', `\${{ secrets.KEY }}\n      NEW: ${read}`);
    assert.equal(found({ build }).length, 2, read);
  }
});

test('a secret that release-build.yml reads without declaring it is named', () => {
  const build = GOOD.build.replace('      KEY:\n        required: true\n', '');
  assert.match(found({ build })[0], /does not declare it/);
});

test('versions that `tauri build` refuses, or that differ on Linux, are named', () => {
  assert.match(found({ packageJson: GOOD.packageJson.replace('2.13.0', '2.12.5') })[0], /2\.12\.5 and the tauri crate 2\.13\.1/);
  assert.match(found({ builder: 'ARG TAURI_CLI_VERSION=2.10.0\n' })[0], /2\.10\.0/);
});

test('missing linux-deb artifact, signing target, or metainfo version mismatch is named', () => {
  assert.match(found({ caller: GOOD.caller.replace('name: linux-deb', 'name: other') })[0], /linux-deb/);
  assert.match(found({ caller: GOOD.caller.replace('dist/*.deb', 'dist/*.rpm') })[0], /dist\/\*\.deb/);
  assert.match(found({ metainfo: GOOD.metainfo.replace('0.1.0', '0.2.0') })[0], /0\.2\.0.*0\.1\.0/);
});
