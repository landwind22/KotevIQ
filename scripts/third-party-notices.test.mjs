import assert from 'node:assert/strict';
import { test } from 'node:test';
import { models, problems, render, shippedCrates, withTexts } from './third-party-notices.mjs';

const part = (change) => ({ name: 'a', version: '1', licence: 'MIT', texts: ['text'], ...change });

test('a part without a licence, or with one that KotevIQ must not ship, stops the build', () => {
  assert.deepEqual(problems([part({})]), []);
  assert.match(problems([part({ licence: '' })])[0], /names no licence/);
  for (const licence of ['GPL-3.0-only', 'AGPL-3.0', 'GNU General Public License v2 (GPLv2)', 'SSPL-1.0', 'MIT AND GPL-2.0', 'BUSL-1.1']) {
    assert.equal(problems([part({ licence })]).length, 1, licence);
  }
});

test('a choice that has an allowed licence passes, and so does a library under the LGPL', () => {
  for (const licence of ['MIT OR GPL-2.0', 'Apache-2.0/MIT', 'LGPL-2.1-only', 'GNU Lesser General Public License v3 (LGPLv3)']) {
    assert.deepEqual(problems([part({ licence })]), [], licence);
  }
});

test('only the named packing tools pass with a licence that is refused', () => {
  const licence = 'GPL-2.0-or-later WITH Bootloader-exception';
  assert.deepEqual(problems([part({ name: 'pyinstaller', licence })]), []);
  assert.equal(problems([part({ name: 'other', licence })]).length, 1);
});

test('a part without a licence file gets the standard text with its authors, and an unknown licence stops the build', () => {
  const standard = new Map([['Apache-2.0', 'the Apache text'], ['BSD-3-Clause', 'Copyright (c) <year> <owner>.']]);
  const text = (licence) => withTexts([part({ licence, holder: 'Ada', texts: [] })], standard)[0].texts;
  assert.match(text('MIT OR Apache-2.0')[0], /Copyright \(c\) Ada/);
  assert.deepEqual(text('Apache Software License'), ['the Apache text']);
  assert.deepEqual(text('BSD-3-Clause'), ['Copyright (c) Ada.']);
  assert.match(problems([part({ licence: 'Odd-1.0', texts: text('Odd-1.0') })])[0], /no text for Odd-1.0/);
});

test('C source that a build script links in counts, and a build tool or a crate of KotevIQ does not', () => {
  const crate = (name, source = 'registry') => ({ id: name, name, source });
  const dep = (pkg, kind) => ({ pkg, name: pkg.replaceAll('-', '_'), dep_kinds: [{ kind }] });
  const metadata = {
    packages: [crate('app', null), crate('ours', null), crate('serde'), crate('openssl-src'), crate('cc'), crate('mock')],
    resolve: {
      nodes: [
        { id: 'app', deps: [dep('ours', null), dep('mock', 'dev')] },
        { id: 'ours', deps: [dep('serde', null), dep('openssl-src', 'build'), dep('cc', 'build')] },
        ...['serde', 'openssl-src', 'cc', 'mock'].map((id) => ({ id, deps: [] })),
      ],
    },
  };
  assert.deepEqual(shippedCrates(metadata, 'app').map((p) => p.name).sort(), ['openssl-src', 'serde']);
});

test('only the models that the worker ships are named', () => {
  const entry = (name, hash) => `\n    - bom_ref: x\n      name: ${name}\n      supplier: S\n      licence: MIT\n      version: 1\n      hash: ${hash}`;
  const manifest = `components:${entry('shipped', 'sha256:aa')}${entry('planned', 'unset')}`;
  assert.deepEqual(models(manifest, [{ sha256: 'aa' }]).map((m) => m.name), ['shipped']);
});

test('a text that many parts share stands there once, with all their names', () => {
  const page = render({ Parts: [part({}), part({ name: 'b', texts: ['text\r\n'] })] });
  assert.equal(page.match(/This applies to/g).length, 1);
  assert.match(page, /This applies to: a 1, b 1\n\ntext/);
});
