import assert from 'node:assert/strict';
import { test } from 'node:test';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { compare, known } from './check-mutants.mjs';

const at = (place, change = 'replace < with <= in due') => `crates/a/src/lib.rs:${place}: ${change}`;
const accepted = `# why\n${known(at('1:1'))}\n`;

test('a known survivor passes wherever its line has moved to', () => {
  assert.deepEqual(compare(at('90:7'), accepted), { found: [], caught: [] });
});

test('a new survivor is named with its place, also when it reads like a known one', () => {
  assert.deepEqual(compare(`${at('90:7')}\n${at('95:7')}`, accepted).found, [at('95:7')]);
  assert.deepEqual(compare(at('3:1', 'delete ! in due'), '').found, [at('3:1', 'delete ! in due')]);
});

test('one that a test notices now has to leave the list', () => {
  assert.deepEqual(compare('', accepted), { found: [], caught: [known(at('1:1'))] });
  assert.deepEqual(compare(at('3:1', 'delete !'), accepted, true), { found: [at('3:1', 'delete !')], caught: [] }, 'a part is missing');
});

test('a report with survivors counts also when it caught nothing, and no report at all is an error', () => {
  const folder = mkdtempSync(join(tmpdir(), 'mutants-'));
  const run = () => spawnSync(process.execPath, ['scripts/check-mutants.mjs', folder, '--incomplete'], { encoding: 'utf8' });
  try {
    assert.match(run().stderr, /no report of a mutation run/);
    mkdirSync(join(folder, 'mutants-a-0'));
    writeFileSync(join(folder, 'mutants-a-0', 'caught.txt'), '');
    writeFileSync(join(folder, 'mutants-a-0', 'missed.txt'), `${at('3:1', 'delete ! in nowhere')}\n`);
    const { status, stdout } = run();
    assert.equal(status, 1);
    assert.equal(stdout, `- no test notices this change: \`${at('3:1', 'delete ! in nowhere')}\`\n`);
  } finally {
    rmSync(folder, { recursive: true });
  }
});
