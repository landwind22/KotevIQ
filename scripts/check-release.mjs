#!/usr/bin/env node
// Release lint (ADR-0087). Fails on what would only show when somebody pushes a version tag: a secret that never
// reaches the build, and versions of the Tauri packages that `tauri build` refuses.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const minor = (version) => version?.split('.').slice(0, 2).join('.');
const names = (source, pattern) => new Set([...source.matchAll(pattern)].map((match) => match[1]));
const missing = (wanted, found) => [...wanted].filter((name) => !found.has(name));

/** The lines of `source` that lie deeper than the line `key:` and right below it. */
function block(source, key) {
  const lines = source.split('\n');
  const start = lines.findIndex((line) => line.replace(/\s#.*/, '').trim() === `${key}:`);
  if (start < 0) return '';
  const depth = (line) => line.length - line.trimStart().length;
  const rest = lines.slice(start + 1);
  const end = rest.findIndex((line) => line.trim() && depth(line) <= depth(lines[start]));
  return rest.slice(0, end < 0 ? undefined : end).join('\n');
}

export function problems({ caller, build, builder, packageJson, cargoLock, metainfo, tauriVersion }) {
  const found = [];
  const expressions = [...build.matchAll(/\$\{\{.*?\}\}/gs)].join('\n');
  const used = names(expressions, /\bsecrets(?:\.|\[')([A-Z0-9_]+)/g);
  // A reusable workflow gets a secret of an environment only from its caller, and otherwise an empty text and no error.
  for (const name of missing(used, names(block(build, 'secrets'), /^\s+([A-Z0-9_]+):/gm))) {
    found.push(`release-build.yml reads ${name} and does not declare it under workflow_call.secrets`);
  }
  for (const name of missing(used, names(block(caller, 'secrets'), /^\s+([A-Z0-9_]+):/gm))) {
    found.push(`release.yml does not pass ${name} to release-build.yml`);
  }
  const signBlock = block(caller, 'sign');
  if (!signBlock.includes('name: linux-deb')) {
    found.push('release.yml does not download the linux-deb artifact');
  }
  if (!signBlock.includes('dist/*.deb')) {
    found.push('release.yml does not sign dist/*.deb');
  }
  const { dependencies, devDependencies } = JSON.parse(packageJson);
  const [api, cli] = [dependencies['@tauri-apps/api'], devDependencies['@tauri-apps/cli']];
  const crate = cargoLock.match(/name = "tauri"\nversion = "([^"]+)"/)?.[1];
  if (minor(api) !== minor(crate)) found.push(`@tauri-apps/api is ${api} and the tauri crate ${crate}`);
  const linuxCli = builder.match(/^ARG TAURI_CLI_VERSION=(\S+)$/m)?.[1];
  if (linuxCli !== cli) found.push(`the Linux builder has the Tauri CLI ${linuxCli} and package.json ${cli}`);
  if (metainfo !== undefined && tauriVersion !== undefined) {
    const releaseVersion = metainfo.match(/<release[^>]*\bversion="([^"]+)"/)?.[1];
    if (releaseVersion !== tauriVersion) {
      found.push(`com.kotev.desktop.metainfo.xml latest release is ${releaseVersion} and tauri.conf.json is ${tauriVersion}`);
    }
  }
  return found;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const read = (...path) => readFileSync(join(import.meta.dirname, '..', ...path), 'utf8');
  const found = problems({
    caller: read('.github', 'workflows', 'release.yml'),
    build: read('.github', 'workflows', 'release-build.yml'),
    builder: read('docker', 'desktop-builder.Dockerfile'),
    packageJson: read('apps', 'desktop', 'package.json'),
    cargoLock: read('Cargo.lock'),
    metainfo: read('apps', 'desktop', 'src-tauri', 'linux', 'com.kotev.desktop.metainfo.xml'),
    tauriVersion: JSON.parse(read('apps', 'desktop', 'src-tauri', 'tauri.conf.json')).version,
  });
  for (const problem of found) console.error(`check-release: ${problem}`);
  if (found.length > 0) process.exit(1);
  console.log('check-release: the release build gets its secrets, and the Tauri versions match');
}
