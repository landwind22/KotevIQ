import assert from 'node:assert/strict';
import { test } from 'node:test';
import { findViolations } from './check-boundaries.mjs';

const pkg = (name, deps) => ({
  name,
  dependencies: deps.map((d) => (typeof d === 'string' ? { name: d, kind: null } : d)),
});
const workspace = (...packages) => ({ packages });

test('a clean layering passes', () => {
  const v = findViolations(workspace(
    pkg('kotev-domain', ['serde', 'uuid', 'jiff', 'thiserror']),
    pkg('kotev-app', ['kotev-domain', 'tokio']),
    pkg('kotev-readiness', ['kotev-domain', 'kotev-app']),
    pkg('kotev-crypto', ['kotev-domain', 'kotev-app', 'chacha20poly1305']),
    pkg('kotev-sync', ['kotev-app', 'kotev-crypto', 'reqwest']),
  ));
  assert.deepEqual(v, []);
});

test('the domain may not reach I/O', () => {
  const v = findViolations(workspace(pkg('kotev-domain', ['serde', 'tokio'])));
  assert.equal(v.length, 1);
  assert.match(v[0], /kotev-domain -> tokio/);
});

test('the application layer may not depend on an adapter', () => {
  const v = findViolations(workspace(
    pkg('kotev-domain', []),
    pkg('kotev-store', ['kotev-app']),
    pkg('kotev-app', ['kotev-domain', 'kotev-store']),
  ));
  assert.match(v.join('\n'), /kotev-app -> kotev-store/);
});

test('feature crates talk only through events, never to each other', () => {
  const v = findViolations(workspace(
    pkg('kotev-readiness', ['kotev-domain']),
    pkg('kotev-polish', ['kotev-domain', 'kotev-readiness']),
  ));
  assert.match(v.join('\n'), /kotev-polish -> kotev-readiness/);
});

test('an adapter may not depend on a feature crate', () => {
  const v = findViolations(workspace(
    pkg('kotev-deadline', ['kotev-domain']),
    pkg('kotev-notify', ['kotev-app', 'kotev-deadline']),
  ));
  assert.match(v.join('\n'), /kotev-notify -> kotev-deadline/);
});

test('only the named crates may link a network client', () => {
  const v = findViolations(workspace(pkg('kotev-audit', ['kotev-app', 'reqwest'])));
  assert.match(v.join('\n'), /kotev-audit -> reqwest/);
});

test('nothing depends on the composition root, even in tests', () => {
  const v = findViolations(workspace(
    pkg('kotev-desktop', []),
    pkg('kotev-testkit', [{ name: 'kotev-desktop', kind: 'dev' }]),
  ));
  assert.match(v.join('\n'), /kotev-testkit -> kotev-desktop/);
});

test('test-only edges across layers are allowed', () => {
  const v = findViolations(workspace(
    pkg('kotev-store', []),
    pkg('kotev-testkit', [{ name: 'kotev-store', kind: 'dev' }]),
  ));
  assert.deepEqual(v, []);
});

test('an unknown crate must be added to the layer table', () => {
  const v = findViolations(workspace(pkg('kotev-mystery', [])));
  assert.match(v[0], /not in the layer table/);
});

test('a crate that drops the workspace lints is reported', () => {
  const meta = workspace(pkg('kotev-app', []));
  const v = findViolations(meta, { 'kotev-app': '[package]\nname = "kotev-app"\n' });
  assert.match(v[0], /must inherit the workspace lints/);
  assert.deepEqual(findViolations(meta, { 'kotev-app': '[lints]\nworkspace = true\n' }), []);
});
