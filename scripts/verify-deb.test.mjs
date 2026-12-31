import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

const REPO_ROOT = join(import.meta.dirname, '..');
const VERIFY_SCRIPT = join(REPO_ROOT, 'scripts', 'verify-deb.sh');
const REAL_METAINFO = join(REPO_ROOT, 'apps', 'desktop', 'src-tauri', 'linux', 'com.kotev.desktop.metainfo.xml');

const VALID_DESKTOP = `[Desktop Entry]
Categories=Office;
Comment=Local-first bid preparation
Exec=kotev-desktop
Icon=kotev-desktop
Name=KotevIQ
Terminal=false
Type=Application
`;

function buildSyntheticDeb(root, { version = '0.1.0', depends = 'libdbus-1-3, libwebkit2gtk-4.1-0, libgtk-3-0', extraFiles = [], metainfo } = {}) {
  const pkgDir = join(root, 'pkg');
  mkdirSync(join(pkgDir, 'DEBIAN'), { recursive: true });
  chmodSync(join(pkgDir, 'DEBIAN'), 0o755);
  mkdirSync(join(pkgDir, 'usr', 'bin'), { recursive: true });
  mkdirSync(join(pkgDir, 'usr', 'lib', 'KotevIQ', 'kotev-worker'), { recursive: true });
  mkdirSync(join(pkgDir, 'usr', 'share', 'applications'), { recursive: true });
  mkdirSync(join(pkgDir, 'usr', 'share', 'metainfo'), { recursive: true });

  writeFileSync(
    join(pkgDir, 'DEBIAN', 'control'),
    `Package: kotev-iq\nVersion: ${version}\nArchitecture: amd64\nMaintainer: kotev\nDepends: ${depends}\nDescription: Synthetic test package\n`,
  );
  const desktopBin = join(pkgDir, 'usr', 'bin', 'kotev-desktop');
  const workerBin = join(pkgDir, 'usr', 'lib', 'KotevIQ', 'kotev-worker', 'kotev-worker');
  writeFileSync(desktopBin, '#!/bin/sh\nexit 0\n');
  writeFileSync(workerBin, '#!/bin/sh\nexit 0\n');
  chmodSync(desktopBin, 0o755);
  chmodSync(workerBin, 0o755);

  writeFileSync(join(pkgDir, 'usr', 'lib', 'KotevIQ', 'THIRD-PARTY-NOTICES.txt'), 'This applies to: openssl-src\n');
  writeFileSync(join(pkgDir, 'usr', 'share', 'applications', 'KotevIQ.desktop'), VALID_DESKTOP);
  writeFileSync(
    join(pkgDir, 'usr', 'share', 'metainfo', 'com.kotev.desktop.metainfo.xml'),
    metainfo ?? readFileSync(REAL_METAINFO, 'utf8'),
  );
  for (const relPath of extraFiles) {
    const full = join(pkgDir, relPath);
    mkdirSync(join(full, '..'), { recursive: true });
    writeFileSync(full, 'x');
  }

  const outDeb = join(root, 'test.deb');
  const build = spawnSync('dpkg-deb', ['--build', pkgDir, outDeb], { encoding: 'utf8' });
  assert.equal(build.status, 0, build.stderr);
  return outDeb;
}

function runVerify(debPath, args = []) {
  return spawnSync('bash', [VERIFY_SCRIPT, debPath, ...args], { encoding: 'utf8' });
}

test('verify-deb.sh accepts a valid package and rejects bad metadata, deps, ImageMath, and metainfo', { skip: process.platform !== 'linux' }, () => {
  const withTemp = (opts, check) => {
    const root = mkdtempSync(join(tmpdir(), 'kotev-verify-deb-'));
    try {
      const deb = buildSyntheticDeb(root, opts);
      check(deb);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  };

  withTemp({}, (deb) => {
    const result = runVerify(deb, ['--expected-version', '0.1.0']);
    assert.equal(result.status, 0, `${result.stdout}\n${result.stderr}`);
  });

  withTemp({ version: '0.2.0' }, (deb) => {
    const result = runVerify(deb, ['--expected-version', '0.1.0']);
    assert.notEqual(result.status, 0);
    assert.match(result.stderr, /Version is '0\.2\.0'/);
  });

  withTemp({ depends: 'libdbus-1-3, libgtk-3-0' }, (deb) => {
    const result = runVerify(deb, ['--expected-version', '0.1.0']);
    assert.notEqual(result.status, 0);
    assert.match(result.stderr, /missing libwebkit2gtk-4\.1-0/);
  });

  withTemp({ extraFiles: ['usr/lib/KotevIQ/kotev-worker/_internal/PIL/ImageMath.py'] }, (deb) => {
    const result = runVerify(deb, ['--expected-version', '0.1.0']);
    assert.notEqual(result.status, 0);
    assert.match(result.stderr, /ImageMath/);
  });

  withTemp({ extraFiles: ['usr/lib/KotevIQ/kotev-worker/_internal/PIL/_imagingmath.cpython-312-x86_64-linux-gnu.so'] }, (deb) => {
    const result = runVerify(deb, ['--expected-version', '0.1.0']);
    assert.notEqual(result.status, 0);
    assert.match(result.stderr, /ImageMath/);
  });

  withTemp({ metainfo: '<component type="desktop-application"><id>com.kotev.desktop</id></component>\n' }, (deb) => {
    const result = runVerify(deb, ['--expected-version', '0.1.0']);
    assert.notEqual(result.status, 0);
  });
});
