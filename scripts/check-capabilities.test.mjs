import assert from 'node:assert/strict';
import { test } from 'node:test';
import { findViolations } from './check-capabilities.mjs';

const clean = () => ({
  commands: ['session', 'pin_authority', 'final_polish'],
  handler: ['session', 'pin_authority', 'final_polish'],
  isolation: ['session', 'pin_authority', 'final_polish'],
  sets: new Map([
    ['main-window', ['allow-session', 'allow-pin-authority', 'allow-final-polish']],
    ['polish-window', ['allow-session', 'allow-final-polish']],
  ]),
  capabilities: [
    { identifier: 'main', windows: ['main'], permissions: ['main-window'] },
    { identifier: 'polish', windows: ['polish'], permissions: ['polish-window'] },
  ],
  configuredWindows: ['main'],
  configuredCapabilities: ['main', 'polish'],
});

test('a clean capability set passes', () => {
  assert.deepEqual(findViolations(clean()), []);
});

test('a command missing from main-window is reported', () => {
  const tree = clean();
  tree.sets.set('main-window', ['allow-session', 'allow-final-polish']);
  assert.match(findViolations(tree).join('\n'), /main-window lacks allow-pin-authority/);
});

test('a polish window that may pin the Authority is reported', () => {
  const tree = clean();
  tree.sets.set('polish-window', ['allow-session', 'allow-final-polish', 'allow-pin-authority']);
  assert.match(findViolations(tree).join('\n'), /polish-window may call pin_authority/);
});

test('a capability that names a single command is reported', () => {
  const tree = clean();
  tree.capabilities[0].permissions = ['allow-session'];
  assert.match(findViolations(tree).join('\n'), /not a permission set/);
});

test('an isolation hook that drops a command is reported', () => {
  const tree = clean();
  tree.isolation = ['session', 'final_polish'];
  assert.match(findViolations(tree).join('\n'), /isolation hook and build.rs name different commands/);
});

test('duplicate commands masquerading as matching length are reported', () => {
  const tree = clean();
  tree.isolation = ['session', 'session', 'final_polish'];
  assert.match(findViolations(tree).join('\n'), /isolation hook and build.rs name different commands/);
});
