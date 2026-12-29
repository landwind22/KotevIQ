#!/usr/bin/env node
// Holds the result of a mutation run against scripts/mutants-accepted.txt. A survivor is a change to the code that no
// test noticed. Those on the list are known, and the list may only get shorter (ADR-0088).
//
// Usage: check-mutants.mjs <folder with the reports of the shards> [--write | --incomplete]
//   --write replaces the list with the survivors of this run
//   --incomplete is for a run of which a part is missing: a change that it does not report was not noticed by a test
import { globSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { pathToFileURL } from 'node:url';

const LIST = 'scripts/mutants-accepted.txt';
const HEAD = `# Changes to the code that no test noticed when this list was made. scripts/check-mutants.mjs reads it (ADR-0088).
# Write a test and take the line off. Do not add one, unless the change makes no difference to anybody.
`;

/** Without the line and the column, which move with every edit above them. */
export const known = (line) => line.replace(/^([^:]+):\d+:\d+: /, '$1: ').trim();

const lines = (text) => text.split('\n').map((line) => line.trim()).filter((line) => line && !line.startsWith('#'));

/** Several survivors can read alike, so they are counted. */
function count(names) {
  const counts = new Map();
  for (const name of names) counts.set(name, (counts.get(name) ?? 0) + 1);
  return counts;
}

export function compare(survivors, accepted, incomplete = false) {
  const allowed = count(lines(accepted));
  const found = [];
  for (const survivor of lines(survivors)) {
    const left = allowed.get(known(survivor)) ?? 0;
    if (left > 0) allowed.set(known(survivor), left - 1);
    else found.push(survivor);
  }
  const caught = incomplete ? [] : [...allowed].flatMap(([name, left]) => Array(left).fill(name));
  return { found, caught };
}

function main([folder, option]) {
  const reports = globSync(join(folder, '**/*.txt'));
  const read = (name) => reports.filter((path) => basename(path) === name).map((path) => readFileSync(path, 'utf8')).join('\n');
  if (lines(read('caught.txt')).length === 0) throw new Error(`no report of a mutation run in ${folder}`);
  // A change that makes a test hang was noticed. Whether it ends as a timeout or as a failure depends on the machine.
  const survivors = read('missed.txt');
  if (option === '--write') {
    writeFileSync(LIST, `${HEAD}${lines(survivors).map(known).sort().join('\n')}\n`);
    return 0;
  }
  const { found, caught } = compare(survivors, readFileSync(LIST, 'utf8'), option === '--incomplete');
  for (const name of found) console.log(`- no test notices this change: \`${name}\``);
  for (const name of caught) console.log(`- a test notices this one now, so take it off ${LIST}: \`${name}\``);
  return found.length + caught.length;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  try {
    process.exitCode = main(process.argv.slice(2)) === 0 ? 0 : 1;
  } catch (error) {
    console.error(`check-mutants: ${error.message}`);
    process.exitCode = 1;
  }
}
