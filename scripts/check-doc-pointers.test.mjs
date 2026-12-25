import assert from 'node:assert/strict';
import { test } from 'node:test';
import { findDangling } from './check-doc-pointers.mjs';

const repo = {
  exists: (path) =>
    ['docs/adr/README.md', 'crates/kotev-sync/src/round.rs', 'fuzz/fuzz_targets/worker_reply.rs', 'scripts'].includes(
      path,
    ),
  words: new Set(['a_pull_takes_directories_first']),
};
const check = (text) => findDangling('docs/architecture/page.md', text, repo);

test('a link to a file the repository holds passes, with or without an anchor', () => {
  assert.deepEqual(check('See [the records](../adr/README.md) and [a rule](../adr/README.md#write-a-new-record).'), []);
});

test('a link to a missing file is reported with its line', () => {
  assert.deepEqual(check('First line.\nSee [the page](missing.md).'), [
    'docs/architecture/page.md:2: link to missing.md',
  ]);
});

test('a web link and a link inside the page are not files', () => {
  assert.deepEqual(check('[C4](https://c4model.com) and [below](#flows).'), []);
});

test('a path in code font must exist, and a line number after it is allowed', () => {
  assert.deepEqual(check('`crates/kotev-sync/src/round.rs:758` and `scripts`.'), []);
  assert.deepEqual(check('`crates/kotev-sync/src/gone.rs`'), [
    'docs/architecture/page.md:1: path crates/kotev-sync/src/gone.rs',
  ]);
});

test('a fuzz target path in code font must exist', () => {
  assert.deepEqual(check('`fuzz/fuzz_targets/worker_reply.rs`'), []);
  assert.deepEqual(check('`fuzz/fuzz_targets/gone.rs`'), [
    'docs/architecture/page.md:1: path fuzz/fuzz_targets/gone.rs',
  ]);
});

test('a pattern or a placeholder is not checked as one path', () => {
  assert.deepEqual(check('`docs/adr/ADR-XXXX-*.md` and `apps/desktop/<name>.json`'), []);
});

test('a long name in code font must be a word of the source', () => {
  assert.deepEqual(check('`a_pull_takes_directories_first`'), []);
  assert.deepEqual(check('`a_test_that_was_renamed_away`'), [
    'docs/architecture/page.md:1: name a_test_that_was_renamed_away',
  ]);
});

test('a short name is not checked, because fields and error codes look the same', () => {
  assert.deepEqual(check('`workpack_id` and `key_not_granted`'), []);
});

test('a fenced block is not read', () => {
  assert.deepEqual(check('```mermaid\nA[`a_test_that_was_renamed_away`] --> B[x](missing.md)\n```'), []);
});
