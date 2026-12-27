#!/usr/bin/env node
// Module-boundary gate (spec section 9, "Module boundaries").
// Reads `cargo metadata` and fails on any dependency edge the layer rules forbid.
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

export const LAYER_OF = {
  'kotev-domain': 'domain',
  'kotev-app': 'app',
  'kotev-sectionalizer': 'feature',
  'kotev-heritage': 'feature',
  'kotev-readiness': 'feature',
  'kotev-polish': 'feature',
  'kotev-deadline': 'feature',
  'kotev-store': 'adapter',
  'kotev-sync': 'adapter',
  'kotev-crypto': 'adapter',
  'kotev-audit': 'adapter',
  'kotev-notify': 'adapter',
  'kotev-ai': 'adapter',
  'kotev-worker-client': 'adapter',
  'kotev-licensing': 'adapter',
  'kotev-testkit': 'testkit',
  'kotev-workpack-api': 'service',
  'kotev-eval': 'harness',
  'kotev-desktop': 'shell',
};

// Workspace crates each layer may name as a normal or build dependency.
const INTERNAL_ALLOWED = {
  domain: [],
  app: ['kotev-domain'],
  feature: ['kotev-domain', 'kotev-app'],
  adapter: ['kotev-domain', 'kotev-app', 'kotev-crypto'],
  testkit: ['kotev-domain', 'kotev-app'],
  service: ['kotev-domain', 'kotev-crypto'],
};

// The domain depends on nothing that performs I/O, so it gets an allow-list. `icu_normalizer` holds Unicode's
// tables, which names in other languages need (ADR-0071).
const DOMAIN_EXTERNAL_ALLOWED = new Set(['serde', 'uuid', 'jiff', 'thiserror', 'icu_normalizer']);

// Frameworks and I/O crates the application layer and the features must never see.
const INNER_EXTERNAL_FORBIDDEN = new Set([
  'rusqlite', 'tauri', 'reqwest', 'lettre', 'axum', 'hyper', 'ureq', 'keyring', 'serialport',
]);

// Privacy rule: only these crates may link a network client or server.
const NETWORK_CRATES = new Set(['reqwest', 'lettre', 'hyper', 'ureq', 'axum', 'tokio-tungstenite']);
const MAY_USE_NETWORK = new Set([
  'kotev-ai', 'kotev-sync', 'kotev-notify', 'kotev-workpack-api', 'kotev-desktop',
]);

// Only the store adapter may opt out of the workspace lints: it loads sqlite-vec.
const MAY_SKIP_WORKSPACE_LINTS = new Set(['kotev-store']);

export function findViolations(metadata, manifests = {}) {
  const violations = [];
  const members = new Set(metadata.packages.map((p) => p.name));

  for (const pkg of metadata.packages) {
    const layer = LAYER_OF[pkg.name];
    if (!layer) {
      violations.push(`${pkg.name}: not in the layer table (scripts/check-boundaries.mjs)`);
      continue;
    }

    const manifest = manifests[pkg.name];
    if (manifest !== undefined && !MAY_SKIP_WORKSPACE_LINTS.has(pkg.name)
      && !/^\[lints\]\s*\nworkspace\s*=\s*true/m.test(manifest)) {
      violations.push(`${pkg.name}: must inherit the workspace lints, which forbid unsafe code`);
    }

    for (const dep of pkg.dependencies) {
      const isDev = dep.kind === 'dev';
      const internal = members.has(dep.name);

      if (internal && dep.name === 'kotev-desktop') {
        violations.push(`${pkg.name} -> kotev-desktop: nothing depends on the composition root`);
        continue;
      }
      // Test-only edges are free, except that nothing reaches into the shell (above).
      if (isDev) continue;

      if (internal) {
        const allowed = INTERNAL_ALLOWED[layer];
        if (allowed && !allowed.includes(dep.name)) {
          violations.push(`${pkg.name} -> ${dep.name}: a ${layer} crate may depend only on [${allowed.join(', ')}]`);
        }
        continue;
      }

      if (layer === 'domain' && !DOMAIN_EXTERNAL_ALLOWED.has(dep.name)) {
        violations.push(`${pkg.name} -> ${dep.name}: the domain may use only ${[...DOMAIN_EXTERNAL_ALLOWED].join(', ')}`);
      }
      if ((layer === 'app' || layer === 'feature') && INNER_EXTERNAL_FORBIDDEN.has(dep.name)) {
        violations.push(`${pkg.name} -> ${dep.name}: ${layer} crates never depend on a framework or an I/O library`);
      }
      if (NETWORK_CRATES.has(dep.name) && !MAY_USE_NETWORK.has(pkg.name)) {
        violations.push(`${pkg.name} -> ${dep.name}: only ${[...MAY_USE_NETWORK].join(', ')} may open a network connection`);
      }
    }
  }
  return violations;
}

function main() {
  const raw = execFileSync('cargo', ['metadata', '--format-version', '1', '--no-deps'], {
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  });
  const metadata = JSON.parse(raw);
  const manifests = Object.fromEntries(
    metadata.packages.map((p) => [p.name, readFileSync(p.manifest_path, 'utf8')]),
  );
  const violations = findViolations(metadata, manifests);
  if (violations.length > 0) {
    console.error(`module boundaries: ${violations.length} forbidden edge(s)`);
    for (const v of violations) console.error(`  ${v}`);
    process.exit(1);
  }
  console.log(`module boundaries: ${metadata.packages.length} crates, no forbidden edge`);
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) main();
