#!/usr/bin/env node
// Writes the notices of everything from outside that the installer ships: Rust crates, npm packages, the Python
// packages of the worker, and the models. Fails for a package without a licence, or with one that KotevIQ must not ship.
//
// Usage: third-party-notices.mjs <worker-licences.json> <out.txt>
//   worker-licences.json: the output of worker/list_licences.py, in the environment that the worker is packed from
import { execFileSync } from 'node:child_process';
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { pathToFileURL } from 'node:url';

const LICENCE_FILE = /^(licen[cs]e|copying|notice|copyright|unlicense)/i;
// A licence that would ask for the source of KotevIQ, or that forbids a commercial use.
const REFUSED = /(?<![A-Za-z])(AGPL|GPL|GNU General Public|GNU Affero|SSPL|BUSL|Elastic|Commons.Clause|CC-BY-NC)/i;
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

/** The models of the AI inventory whose file worker/models.json fetches. */
export function models(manifest, files) {
  return manifest.split(/\n {4}- bom_ref: /).slice(1).flatMap((entry) => {
    const field = (key) => new RegExp(`^ {6}${key}: (.+)$`, 'm').exec(entry)?.[1] ?? '';
    const shipped = files.some((file) => field('hash') === `sha256:${file.sha256}`);
    if (!shipped) return [];
    return [{ name: field('name'), version: field('version'), licence: field('licence'), holder: field('supplier'), texts: [] }];
  });
}

/** A package that holds no licence file gets the standard text of its licence, with its authors as the holder. */
export function withTexts(packages, standard) {
  return packages.map((p) => {
    if (p.texts.length > 0) return p;
    const holder = p.holder ?? `the authors of ${p.name}`;
    if (/\bMIT\b/.test(p.licence)) return { ...p, texts: [MIT(holder)] };
    const ids = p.licence.split(/\s+AND\s+/).map((id) => (/^Apache\b/.test(id) ? 'Apache-2.0' : id));
    const known = ids.filter((id) => standard.has(id));
    return { ...p, texts: known.map((id) => standard.get(id).replace('<year> <owner>', holder)) };
  });
}

/** What must be put right before anything ships. */
export function problems(packages) {
  return packages.flatMap(({ name, version, licence, texts }) => {
    if (!licence) return [`${name} ${version} names no licence`];
    // One of several choices is enough, so only a licence that is refused in each of them stops a release.
    const refused = !ALLOWED.has(name) && licence.split(/\s+OR\s+|\//).every((choice) => REFUSED.test(choice));
    if (refused) return [`${name} ${version}: ${licence}`];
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
  const shippedModels = models(readFileSync('governance/ai_risk_manifest.yaml', 'utf8'), JSON.parse(readFileSync('worker/models.json', 'utf8')));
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
