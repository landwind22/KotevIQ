import assert from 'node:assert/strict';
import { test } from 'node:test';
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
