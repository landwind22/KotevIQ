#!/usr/bin/env node
// Requirement-to-test report (spec section 9, "Auditability and supply chain").
// Test names carry requirement IDs, for example `fr_41_blocks_go_when_gate_unmet`. This script
// lists every ID from docs/reference/requirement-ids.txt with the tests that name it, and the IDs
// that no test names yet. It also checks that each `verified_by` entry in
// governance/ai_risk_manifest.yaml names a test that exists.
//
// Exit code 1 means a test cites an ID the specification does not have, or a `verified_by`
// entry names no test. An untested ID is reported but does not fail the run.
import { mkdirSync, readdirSync, readFileSync, writeFileSync, existsSync } from 'node:fs';
import { dirname, extname, join, relative, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const ID_PATTERN = /\b(FR|UC|C|T|E|N)-(\d+)\b/g;
const TEST_ID = /^(?:test_)?(fr|uc|c|t|e|n)_(\d+)(?:_|\s|$)/i;

// `#[test]`, `#[tokio::test]` and the like, then any further attributes, then the function.
const RUST_TEST = /#\[(?:[\w:]+::)?test\b[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+([A-Za-z_]\w*)/g;
// The look-behind skips method calls such as `pattern.test('text')`.
const JS_TEST = /(?<![.\w$])(?:test|it)(?:\.\w+)*\(\s*(['"`])((?:(?!\1)[^\\\n]|\\.)+)\1/g;
const PY_TEST = /^\s*(?:async\s+)?def\s+(test_\w+)\s*\(/gm;

const LANGUAGE_OF = {
  '.rs': 'rust', '.ts': 'js', '.tsx': 'js', '.mts': 'js', '.js': 'js', '.mjs': 'js', '.cjs': 'js', '.py': 'python',
};
const SKIPPED_DIRS = new Set(['target', 'node_modules', 'dist', '__pycache__']);
// Its fixtures are fake test names, not tests of the product.
const SKIPPED_FILES = new Set(['scripts/requirements-report.test.mjs']);

/** Canonical form of an ID: upper-case prefix, a hyphen, at least two digits ("FR-03"). */
export function canonicalId(prefix, digits) {
  return `${prefix.toUpperCase()}-${String(Number(digits)).padStart(2, '0')}`;
}

/** Every requirement ID in a text, in order of first appearance, without duplicates. */
export function parseIds(text) {
  const seen = new Set();
  for (const [, prefix, digits] of text.matchAll(ID_PATTERN)) seen.add(canonicalId(prefix, digits));
  return [...seen];
}

/** The names of the tests defined in one file. */
// shortcut: a skipped or ignored test still counts; teach the patterns `#[ignore]` and `.skip` if that misleads.
export function testNamesIn(path, content) {
  switch (LANGUAGE_OF[extname(path)]) {
    case 'rust': return [...content.matchAll(RUST_TEST)].map((m) => m[1]);
    case 'js': return [...content.matchAll(JS_TEST)].map((m) => m[2]);
    case 'python': return [...content.matchAll(PY_TEST)].map((m) => m[1]);
    default: return [];
  }
}

/** The requirement ID a test name starts with, or null. */
export function requirementOf(testName) {
  const m = TEST_ID.exec(testName);
  return m ? canonicalId(m[1], m[2]) : null;
}

/** The `verified_by` entries of the risk manifest, except the literal `none-yet`. */
// Reads only the block-list form `verified_by:` followed by `- item` lines, which the manifest uses.
export function verifiedByPointers(manifestText) {
  const pointers = [];
  let keyIndent = -1;
  for (const line of manifestText.split('\n')) {
    const key = /^(\s*)(-\s+)?verified_by:\s*$/.exec(line);
    if (key) {
      keyIndent = key[1].length + (key[2]?.length ?? 0);
      continue;
    }
    const item = /^(\s*)-\s+(.*)$/.exec(line);
    if (keyIndent < 0 || !item || item[1].length < keyIndent) {
      keyIndent = -1;
      continue;
    }
    const value = item[2].replace(/\s+#.*$/, '').trim().replace(/^(['"])(.*)\1$/, '$2');
    if (value !== 'none-yet') pointers.push(value);
  }
  return pointers;
}

/**
 * Builds the report from the specification's IDs, the source files and the risk manifest.
 * @param {string[]} specIds canonical IDs, in the order the report lists them
 * @param {{path: string, content: string}[]} files
 * @param {string} [manifestText]
 */
export function buildReport(specIds, files, manifestText = '') {
  const testsById = new Map(specIds.map((id) => [id, []]));
  const unknown = new Map();
  const allNames = new Set();
  let idTests = 0;

  for (const { path, content } of files) {
    for (const name of testNamesIn(path, content)) {
      allNames.add(name);
      const id = requirementOf(name);
      if (!id) continue;
      idTests += 1;
      const bucket = testsById.get(id) ?? unknown.get(id) ?? [];
      if (!testsById.has(id)) unknown.set(id, bucket);
      bucket.push({ name, path });
    }
  }

  const requirements = specIds.map((id) => ({ id, tests: testsById.get(id) }));
  const untested = requirements.filter((r) => r.tests.length === 0).map((r) => r.id);
  const danglingPointers = verifiedByPointers(manifestText).filter((p) => !allNames.has(p));
  return {
    summary: {
      requirement_ids: specIds.length,
      tested: specIds.length - untested.length,
      untested: untested.length,
      tests_naming_an_id: idTests,
      unknown_ids: unknown.size,
      dangling_verified_by: danglingPointers.length,
    },
    requirements,
    untested,
    unknown_ids: [...unknown].map(([id, tests]) => ({ id, tests })),
    dangling_verified_by: danglingPointers,
  };
}

const testList = (tests) => tests.map((t) => `\`${t.name}\` (${t.path})`).join('<br>');

export function toMarkdown(report) {
  const s = report.summary;
  const lines = [
    '# Requirement-to-test report',
    '',
    'Generated by `node scripts/requirements-report.mjs`. Do not edit by hand.',
    '',
    `${s.requirement_ids} requirement IDs. ${s.tested} have at least one test and ${s.untested} have none.`,
    `${s.tests_naming_an_id} tests carry a requirement ID.`,
    '',
    '## Requirements with tests',
    '',
    '| ID | Tests |',
    '|---|---|',
    ...report.requirements.filter((r) => r.tests.length > 0).map((r) => `| ${r.id} | ${testList(r.tests)} |`),
    '',
    '## Requirements with no test yet',
    '',
    report.untested.length > 0 ? report.untested.join(', ') : 'None.',
  ];
  if (report.unknown_ids.length > 0) {
    lines.push('', '## Tests that cite an ID the specification does not have', '', '| ID | Tests |', '|---|---|');
    for (const u of report.unknown_ids) lines.push(`| ${u.id} | ${testList(u.tests)} |`);
  }
  if (report.dangling_verified_by.length > 0) {
    lines.push('', '## `verified_by` entries that name no test', '');
    for (const p of report.dangling_verified_by) lines.push(`- \`${p}\``);
  }
  return `${lines.join('\n')}\n`;
}

function sourceFiles(root) {
  const files = [];
  const walk = (dir) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      if (entry.name.startsWith('.') || SKIPPED_DIRS.has(entry.name)) continue;
      const full = join(dir, entry.name);
      const path = relative(root, full).split('\\').join('/');
      if (entry.isDirectory()) walk(full);
      else if (LANGUAGE_OF[extname(entry.name)] && !SKIPPED_FILES.has(path)) {
        files.push({ path, content: readFileSync(full, 'utf8') });
      }
    }
  };
  walk(root);
  return files;
}

function main(argv) {
  const arg = (flag, fallback) => {
    const i = argv.indexOf(flag);
    return i >= 0 && argv[i + 1] ? resolve(argv[i + 1]) : fallback;
  };
  const root = arg('--root', resolve(dirname(fileURLToPath(import.meta.url)), '..'));
  const out = arg('--out', join(root, 'target', 'requirements-report'));
  const manifestPath = join(root, 'governance', 'ai_risk_manifest.yaml');

  const specIds = parseIds(readFileSync(join(root, 'docs', 'reference', 'requirement-ids.txt'), 'utf8'));
  const manifest = existsSync(manifestPath) ? readFileSync(manifestPath, 'utf8') : '';
  const report = buildReport(specIds, sourceFiles(root), manifest);

  mkdirSync(out, { recursive: true });
  writeFileSync(join(out, 'requirements.json'), `${JSON.stringify(report, null, 2)}\n`);
  writeFileSync(join(out, 'requirements.md'), toMarkdown(report));

  const s = report.summary;
  console.log(`requirements: ${s.tested} of ${s.requirement_ids} IDs have a test, ${s.untested} have none; `
    + `${s.tests_naming_an_id} tests carry an ID; report in ${relative(process.cwd(), out) || '.'}`);
  if (s.unknown_ids > 0 || s.dangling_verified_by > 0) {
    for (const u of report.unknown_ids) console.error(`  unknown ID ${u.id} in ${u.tests.map((t) => t.name).join(', ')}`);
    for (const p of report.dangling_verified_by) console.error(`  verified_by names no test: ${p}`);
    process.exit(1);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main(process.argv.slice(2));
