import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

/** The pages for people who use the window. What stands in bold there is a label of the window, and nothing else. */
const PAGES = [
  'docs/user-guide.md',
  'docs/runbooks/change-a-key-holders-role.md',
  'docs/runbooks/delete-a-tender-early.md',
  'docs/runbooks/enrol-a-pc.md',
  'docs/runbooks/lost-or-departed-laptop.md',
  'docs/runbooks/make-a-reference-library.md',
  'docs/runbooks/recover-with-the-recovery-kit.md',
  'docs/runbooks/replace-the-authority-pc.md',
  'docs/runbooks/respond-to-a-sync-or-clock-alert.md',
  'docs/runbooks/respond-to-an-escalated-reminder.md',
  'docs/runbooks/score-a-bid-blind.md',
  'docs/runbooks/start-an-organisation.md',
];

const texts = (node) => (typeof node === 'string' ? [node] : Object.values(node).flatMap(texts));
const labels = texts(JSON.parse(readFileSync('apps/desktop/src/shared/i18n/en.json', 'utf8')));

/** A label as a pattern: a value stands where it has a placeholder, and a page may leave out what follows its own words. */
function pattern(label) {
  const [words, ...rest] = label.split(/\{\{.*?\}\}/).map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  if (rest.length === 0) return `${words.replace(/\\\.$/, '')}\\.?`;
  // One word before the value, such as "The" or "Page", would let almost any text pass. So the rest counts too, and
  // where there is none, the value is a number, as in "Evaluator 1".
  if (!/\p{L}\s+\p{L}|:\s*$/u.test(words)) {
    if (/\p{L}{3}.*\p{L}{3}/u.test(rest.join(' '))) return [words, ...rest].join('.+');
    return /\p{L}{3}/u.test(words) ? `${words}\\d+` : null;
  }
  return `${words.trim().replace(/:$/, '')}(?:${words.endsWith(' ') ? ':? ' : ''}.+)?`;
}
const isLabel = new RegExp(`^(?:${labels.map(pattern).filter(Boolean).join('|')})$`);

for (const page of PAGES) {
  test(`${page} names only labels that the window has`, () => {
    const prose = readFileSync(page, 'utf8').replace(/```.*?```/gs, '');
    const named = [...prose.matchAll(/\*\*(.+?)\*\*/gs)].map((found) => found[1].replace(/\s+/g, ' '));
    assert.ok(named.length > 0, 'the page names no label');
    assert.deepEqual(named.filter((label) => !isLabel.test(label)), []);
  });
}
