import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { buildReport, parseIds, requirementOf, testNamesIn, toMarkdown, verifiedByPointers } from './requirements-report.mjs';

const RUST = `
#[test]
fn c_14_editing_any_field_breaks_the_chain() {}

fn fr_41_helper_that_is_not_a_test() {}

#[tokio::test]
#[ignore = "slow"]
async fn fr_41_blocks_go_when_gate_unmet() {}

proptest! {
    #[test]
    fn the_fold_does_not_depend_on_arrival_order(seed in 0u64..10) {}
}
`;
const TS = `
test('fr_40 readiness is the weighted average', () => {});
it("uc_10 a rejected review reopens the tender", () => {});
describe('t_03 is a group, not a test', () => {});
const ok = /x/.test('n_01 a method call is not a test');
`;
const PY = `
def test_n_01_the_morning_digest_lists_due_tasks():
    pass

async def test_fr_3_padding_matches_the_spec():
    pass

def n_02_helper():
    pass
`;

test('Rust tests are found by their attribute, helpers are not', () => {
  assert.deepEqual(testNamesIn('crates/x/tests/a.rs', RUST), [
    'c_14_editing_any_field_breaks_the_chain',
    'fr_41_blocks_go_when_gate_unmet',
    'the_fold_does_not_depend_on_arrival_order',
  ]);
});

test('TypeScript test and it calls are found, describe and method calls are not', () => {
  assert.deepEqual(testNamesIn('apps/desktop/src/a.test.ts', TS), [
    'fr_40 readiness is the weighted average',
    'uc_10 a rejected review reopens the tender',
  ]);
});

test('Python tests need the pytest prefix', () => {
  assert.deepEqual(testNamesIn('worker/tests/test_a.py', PY), [
    'test_n_01_the_morning_digest_lists_due_tasks',
    'test_fr_3_padding_matches_the_spec',
  ]);
});

test('a file in another language yields nothing', () => {
  assert.deepEqual(testNamesIn('docs/README.md', RUST), []);
});

test('a test name maps to the ID in the form the specification writes it', () => {
  assert.equal(requirementOf('fr_41_blocks_go_when_gate_unmet'), 'FR-41');
  assert.equal(requirementOf('test_fr_3_padding_matches_the_spec'), 'FR-03');
  assert.equal(requirementOf('fr_100_three_digits_stay'), 'FR-100');
  assert.equal(requirementOf('uc_10 a rejected review'), 'UC-10');
  assert.equal(requirementOf('e_07_a_key_rotated_out_can_no_longer_write'), 'E-07');
  assert.equal(requirementOf('the_fold_does_not_depend_on_arrival_order'), null);
  assert.equal(requirementOf('c14_without_a_separator'), null);
});

test('IDs are read from free text in order, without duplicates', () => {
  assert.deepEqual(parseIds('# rules\nC-01\nFR-41 and C-01 again\nUC-16\nnot an id: AES-256, SHA-256, NFR-1'), [
    'C-01', 'FR-41', 'UC-16',
  ]);
});

test('the report lists tests per ID, the untested IDs and IDs the spec does not have', () => {
  const report = buildReport(['FR-03', 'FR-40', 'FR-41', 'C-14', 'C-15', 'N-01', 'UC-10'], [
    { path: 'crates/x/tests/a.rs', content: `${RUST}\n#[test]\nfn c_99_not_in_the_spec() {}\n` },
    { path: 'apps/desktop/src/a.test.ts', content: TS },
    { path: 'worker/tests/test_a.py', content: PY },
  ]);
  assert.deepEqual(report.requirements.find((r) => r.id === 'FR-41').tests, [
    { name: 'fr_41_blocks_go_when_gate_unmet', path: 'crates/x/tests/a.rs' },
  ]);
  assert.deepEqual(report.untested, ['C-15']);
  assert.deepEqual(report.unknown_ids, [{ id: 'C-99', tests: [{ name: 'c_99_not_in_the_spec', path: 'crates/x/tests/a.rs' }] }]);
  assert.deepEqual(report.summary, {
    requirement_ids: 7, tested: 6, untested: 1, tests_naming_an_id: 7, unknown_ids: 1, dangling_verified_by: 0,
  });
});

test('verified_by entries are read from block lists and none-yet is not a pointer', () => {
  const manifest = [
    'risks:',
    '  - id: R-01',
    '    verified_by:',
    '      - c_13_mode_b_is_off_by_default',
    '      - "uc_10 a rejected review reopens the tender"  # an interface test',
    '  - id: R-02',
    '    verified_by:',
    '      - none-yet',
    '    owner: founders',
  ].join('\n');
  assert.deepEqual(verifiedByPointers(manifest), [
    'c_13_mode_b_is_off_by_default',
    'uc_10 a rejected review reopens the tender',
  ]);
});

test('a verified_by entry that names no test is reported', () => {
  const manifest = 'risks:\n  - verified_by:\n      - c_14_editing_any_field_breaks_the_chain\n      - c_14_a_test_nobody_wrote\n';
  const report = buildReport(['C-14'], [{ path: 'a.rs', content: RUST }], manifest);
  assert.deepEqual(report.dangling_verified_by, ['c_14_a_test_nobody_wrote']);
});

test('the Markdown names each tested ID with its tests and lists the untested ones', () => {
  const md = toMarkdown(buildReport(['C-14', 'C-15', 'FR-41'], [{ path: 'a.rs', content: RUST }]));
  assert.match(md, /\| C-14 \| `c_14_editing_any_field_breaks_the_chain` \(a\.rs\) \|/);
  assert.match(md, /## Requirements with no test yet\n\nC-15\n/);
  assert.doesNotMatch(md, /does not have/);
});

test('the command writes both reports and fails on a verified_by entry that names no test', () => {
  const root = mkdtempSync(join(tmpdir(), 'req-report-'));
  const write = (path, content) => {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), content);
  };
  write('docs/reference/requirement-ids.txt', '# fixture\nC-14\nC-15\nFR-41\n');
  write('crates/x/tests/a.rs', RUST);
  write('target/debug/ignored.rs', '#[test]\nfn c_15_build_output_is_not_scanned() {}\n');
  write('governance/ai_risk_manifest.yaml', 'risks:\n  - verified_by:\n      - c_14_editing_any_field_breaks_the_chain\n');
  const script = join(dirname(fileURLToPath(import.meta.url)), 'requirements-report.mjs');
  const out = join(root, 'out');

  execFileSync(process.execPath, [script, '--root', root, '--out', out], { encoding: 'utf8' });
  const report = JSON.parse(readFileSync(join(out, 'requirements.json'), 'utf8'));
  assert.deepEqual(report.untested, ['C-15']);
  assert.match(readFileSync(join(out, 'requirements.md'), 'utf8'), /^# Requirement-to-test report/);

  write('governance/ai_risk_manifest.yaml', 'risks:\n  - verified_by:\n      - c_14_renamed_away\n');
  assert.throws(
    () => execFileSync(process.execPath, [script, '--root', root, '--out', out], { stdio: 'pipe' }),
    (err) => err.status === 1 && /verified_by names no test: c_14_renamed_away/.test(err.stderr.toString()),
  );
});
