#!/usr/bin/env node
// Writes the notices of everything from outside that the installer ships: Rust crates, npm packages, the Python
// packages of the worker, and the models. Fails for a package without a licence, or with one that KotevIQ must not ship.
//
// Usage: third-party-notices.mjs <worker-licences.json> <out.txt>
//   worker-licences.json: the output of worker/list_licences.py, in the environment that the worker is packed from
import { execFileSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { pathToFileURL } from 'node:url';

const LICENCE_FILE = /^(licen[cs]e|copying|notice|copyright|unlicense)/i;
// A licence that would ask for the source of KotevIQ, or that forbids a commercial use.
const REFUSED =
  /(?<![A-Za-z])(AGPL|GPL|GNU General Public|GNU Affero|SSPL|BUSL|Elastic|Commons.Clause|CC-BY-NC)|non-?commercial|proprietary|(educational|home) use|but restricted/i;
// What packages write in place of the SPDX name.
const ALIASES = new Map([
  ['Apache Software License', 'Apache-2.0'],
  ['Apache License 2.0', 'Apache-2.0'],
  ['Apache 2.0', 'Apache-2.0'],
  ['MIT License', 'MIT'],
]);
// Refused by the name of their licence, but what ships of them may go out with a program under any licence.
const ALLOWED = new Map([
  ['pyinstaller', 'GPL-2.0-or-later WITH Bootloader-exception'], // Only its boot program ships, which the exception is for.
  ['pyinstaller-hooks-contrib', 'Apache-2.0'], // Only its run-time hooks ship. The hooks under the GPL run while it packs.
]);

const MIT = (holder) => `MIT License

Copyright (c) ${holder}

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
`;

/**
 * The choices that a licence expression leaves. Each is a list of licences that apply together. Words between the
 * operators stay together, so a text that is no expression, such as "GNU General Public License v2 (GPLv2)", is one licence.
 */
export function choices(expression) {
  const tokens = expression.replace(/(?<=[\w.+-]) ?\/ ?(?=[\w.+-])/g, ' OR ').match(/[()]|[^()\s]+/g) ?? [];
  let at = 0;
  const either = () => {
    const found = together();
    while (tokens[at] === 'OR') {
      at += 1;
      found.push(...together());
    }
    return found;
  };
  const together = () => {
    let found = one();
    while (tokens[at] === 'AND') {
      at += 1;
      const next = one();
      found = found.flatMap((a) => next.map((b) => [...a, ...b]));
    }
    return found;
  };
  const one = () => {
    if (tokens[at] === '(') {
      at += 1;
      const inside = either();
      at += 1;
      return inside;
    }
    const words = [];
    for (let open = 0; at < tokens.length && (open > 0 || !['AND', 'OR', ')'].includes(tokens[at])); at += 1) {
      open += Number(tokens[at] === '(') - Number(tokens[at] === ')');
      words.push(tokens[at]);
    }
    const name = words.join(' ');
    return [[ALIASES.get(name) ?? name]];
  };
  const found = either();
  // Something that this cannot read is one licence that nobody knows, so it stops the build.
  return at === tokens.length ? found : [[expression]];
}

const allowed = (licence) => choices(licence).filter((together) => !together.some((name) => REFUSED.test(name)));

/** Every licence file of a package, also the ones of C code that it brings along two folders down. */
export function licenceTexts(folder, depth = 2) {
  return readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
    const path = join(folder, entry.name);
    if (entry.isDirectory()) return depth > 0 && entry.name !== 'node_modules' ? licenceTexts(path, depth - 1) : [];
    return LICENCE_FILE.test(entry.name) && !/\.(rs|js|ts|py|html)$/.test(entry.name) ? [readFileSync(path, 'utf8')] : [];
  });
}

/** The crates that reach the program: normal dependencies, and the build ones that hold C source, such as openssl-src. */
export function shippedCrates(metadata, root) {
  const packages = new Map(metadata.packages.map((p) => [p.id, p]));
  const nodes = new Map(metadata.resolve.nodes.map((n) => [n.id, n]));
  const waiting = [metadata.packages.find((p) => p.name === root).id];
  const seen = new Set();
  while (waiting.length > 0) {
    const id = waiting.pop();
    if (seen.has(id)) continue;
    seen.add(id);
    for (const dep of nodes.get(id).deps) {
      const linked = dep.dep_kinds.some((k) => k.kind === null || (k.kind === 'build' && dep.name.endsWith('_src')));
      if (linked) waiting.push(dep.pkg);
    }
  }
  return [...seen].map((id) => packages.get(id)).filter((p) => p.source !== null);
}

function rust() {
  const args = ['metadata', '--locked', '--format-version', '1', '--features', 'kotev-desktop/shell'];
  const host = /host: (.+)/.exec(execFileSync('rustc', ['-vV'], { encoding: 'utf8' }))[1].trim();
  const output = execFileSync('cargo', [...args, '--filter-platform', host], { encoding: 'utf8', maxBuffer: 1 << 28 });
  return shippedCrates(JSON.parse(output), 'kotev-desktop').map((p) => ({
    name: p.name,
    version: p.version,
    licence: p.license ?? '',
    holder: p.authors.join(', ') || `the authors of ${p.name} (${p.repository ?? 'crates.io'})`,
    texts: licenceTexts(dirname(p.manifest_path)),
  }));
}

function npm() {
  const output = execFileSync('pnpm', ['--dir', 'apps/desktop', 'licenses', 'list', '--prod', '--json'], {
    encoding: 'utf8',
    shell: process.platform === 'win32',
  });
  return Object.values(JSON.parse(output)).flat().map((p) => ({
    name: p.name,
    version: p.versions.join(', '),
    licence: p.license,
    holder: p.author ?? `the authors of ${p.name}`,
    texts: p.paths.flatMap((path) => licenceTexts(path, 0)),
  }));
}

/**
 * The models of the AI inventory that are among `files`. A file that the inventory does not name comes without a licence,
 * which stops the build. The settings of a model have no entry of their own: they lie beside its file.
 */
export function models(manifest, files) {
  const named = new Map(
    manifest.split(/\n {4}- bom_ref: /).slice(1).map((entry) => {
      const field = (key) => new RegExp(`^ {6}${key}: (.+)$`, 'm').exec(entry)?.[1] ?? '';
      const part = { name: field('name'), version: field('version'), licence: field('licence'), holder: field('supplier') };
      return [field('hash'), { ...part, texts: [] }];
    }),
  );
  const entry = (file) => named.get(`sha256:${file.sha256}`);
  const folders = new Set(files.filter(entry).map((file) => dirname(file.path)));
  return files.flatMap((file) => {
    if (entry(file)) return [entry(file)];
    if (file.path.endsWith('.json') && folders.has(dirname(file.path))) return [];
    return [{ name: file.path, version: file.sha256, licence: '', texts: [] }];
  });
}

/** A package that holds no licence file gets the standard text of its licence, with its authors as the holder. */
export function withTexts(packages, standard) {
  return packages.map((p) => {
    const own = p.texts.filter((text) => text.trim() !== '');
    if (own.length > 0) return { ...p, texts: own };
    const holder = p.holder ?? `the authors of ${p.name}`;
    const known = (name) => name === 'MIT' || standard.has(name);
    const chosen = allowed(p.licence).find((together) => together.every(known)) ?? [];
    const text = (name) => (name === 'MIT' ? MIT(holder) : standard.get(name).replace('<year> <owner>', holder));
    return { ...p, texts: chosen.map(text) };
  });
}

/** What must be put right before anything ships. */
export function problems(packages) {
  return packages.flatMap(({ name, version, licence, texts }) => {
    if (!licence) return [`${name} ${version} names no licence`];
    // One of several choices is enough, so only a licence that is refused in each of them stops a release.
    if (!ALLOWED.has(name) && allowed(licence).length === 0) return [`${name} ${version}: ${licence}`];
    return texts.length === 0 ? [`${name} ${version}: no text for ${licence}`] : [];
  });
}

export function render(groups) {
  const all = Object.values(groups).flat();
  const users = new Map();
  for (const { name, version, texts } of all) {
    for (const text of new Set(texts.map((t) => t.replaceAll('\r\n', '\n').trim()))) {
      users.set(text, [...(users.get(text) ?? []), `${name} ${version}`]);
    }
  }
  const line = '='.repeat(100);
  const lists = Object.entries(groups).map(([title, packages]) => {
    const rows = packages.map((p) => `  ${p.name} ${p.version}: ${p.licence}`).sort((a, b) => a.localeCompare(b, 'en'));
    return `${title}\n\n${[...new Set(rows)].join('\n')}\n`;
  });
  const texts = [...users].map(([text, names]) => `${line}\nThis applies to: ${names.sort().join(', ')}\n\n${text}\n`);
  return `KotevIQ holds the work of others. This file names each part, its licence and its notice.\n\n${lists.join('\n')}\n${texts.join('\n')}`;
}

function main([workerFile, out]) {
  const python = JSON.parse(readFileSync(workerFile, 'utf8'));
  const standard = new Map(
    readdirSync('scripts/licence-texts').map((name) => [name.replace(/\.txt$/, ''), readFileSync(join('scripts/licence-texts', name), 'utf8')]),
  );
  // A worker that was packed without its models ships none of them (docker/desktop-builder.Dockerfile).
  const packed = JSON.parse(readFileSync('worker/models.json', 'utf8')).filter((file) => existsSync(join('worker/models', file.path)));
  const shippedModels = models(readFileSync('governance/ai_risk_manifest.yaml', 'utf8'), packed);
  const groups = {
    'Rust crates': rust(),
    'Packages of the interface': npm(),
    'Python and the packages of the PDF reader': python.map((p) => ({ ...p, licence: ALLOWED.get(p.name) ?? p.licence })),
    Models: shippedModels,
  };
  for (const title of Object.keys(groups)) groups[title] = withTexts(groups[title], standard);
  const found = problems(Object.values(groups).flat());
  if (found.length > 0) throw new Error(`these cannot ship as they are:\n  ${found.join('\n  ')}`);
  writeFileSync(out, render(groups));
  console.log(`third-party notices: ${Object.entries(groups).map(([title, list]) => `${title} ${list.length}`).join(', ')}`);
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(`third-party-notices: ${error.message}`);
    process.exit(1);
  }
}
