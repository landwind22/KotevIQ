#!/usr/bin/env node
// Documentation pointer gate (ADR-0052). Fails when a page links to a file, names a path or
// names a test that the repository does not hold.
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { posix } from 'node:path';
import { pathToFileURL } from 'node:url';

// Records are not checked. An accepted ADR is never edited, the fold contract is a copy of a
// working file whose pointers lead outside the repository, and the changelog is generated.
const RECORDS = [/^docs\/adr\/ADR-\d{4}-/, /^docs\/architecture\/fold-contract\.md$/, /^CHANGELOG\.md$/];
const SOURCE = /\.(rs|py|ts|tsx|mjs|sh|yml|yaml|toml|json|sql)$/;
const REPO_PATH = /^(apps|crates|fuzz|services|scripts|docs|eval|worker|governance|\.github)\//;
// A pattern or a placeholder is not one path.
const NOT_ONE_PATH = /[*{}<>\s]|\.\.\./;
// A test or function name: lower-case words joined by at least three underscores. A shorter
// name is too often a field or an error code to demand that the source holds it.
const LONG_NAME = /^[a-z][a-z0-9]*(_[a-z0-9]+){3,}$/;

/// The pointers of one page that lead nowhere, as `page:line: what`.
export function findDangling(page, text, { exists, words }) {
  const dangling = [];
  let fenced = false;
  text.split('\n').forEach((line, index) => {
    if (line.trimStart().startsWith('```')) {
      fenced = !fenced;
      return;
    }
    if (fenced) return;
    const at = `${page}:${index + 1}`;
    for (const [, target] of line.matchAll(/\]\(([^)\s]+)\)/g)) {
      if (/^(https?:|mailto:|#)/.test(target)) continue;
      const file = target.split('#')[0];
      if (file && !exists(posix.normalize(posix.join(posix.dirname(page), file)))) {
        dangling.push(`${at}: link to ${target}`);
      }
    }
    for (const [, code] of line.matchAll(/`([^`]+)`/g)) {
      if (REPO_PATH.test(code) && !NOT_ONE_PATH.test(code)) {
        if (!exists(code.replace(/:\d+$/, ''))) dangling.push(`${at}: path ${code}`);
      } else if (LONG_NAME.test(code) && !words.has(code)) {
        dangling.push(`${at}: name ${code}`);
      }
    }
  });
  return dangling;
}

function main() {
  const tracked = execFileSync('git', ['ls-files'], { encoding: 'utf8', maxBuffer: 1 << 26 })
    .split('\n')
    .filter((file) => file && existsSync(file));
  const words = new Set();
  for (const file of tracked.filter((f) => SOURCE.test(f))) {
    for (const word of readFileSync(file, 'utf8').match(/[A-Za-z0-9_]+/g) ?? []) {
      if (LONG_NAME.test(word)) words.add(word);
    }
  }
  const pages = tracked.filter((f) => f.endsWith('.md') && !RECORDS.some((record) => record.test(f)));
  const dangling = pages.flatMap((page) =>
    findDangling(page, readFileSync(page, 'utf8'), { exists: existsSync, words }),
  );
  if (dangling.length > 0) {
    console.error(`documentation pointers: ${dangling.length} lead nowhere`);
    for (const d of dangling) console.error(`  ${d}`);
    process.exit(1);
  }
  console.log(`documentation pointers: ${pages.length} pages, every link, path and test name resolves`);
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) main();
