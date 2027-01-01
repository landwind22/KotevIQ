#!/usr/bin/env node
// Capability lint (ADR-0036, ADR-0039). Fails when a window may call a command the
// permission sets, the isolation hook, or the shell handler do not agree on.
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const MAIN_ONLY = [
  'this_pc',
  'pin_authority',
  'first_recovery_kit',
  'start_organisation',
  'choose_work_pack_folder',
  'recover_keys',
  'change_recovery_kit',
  'rewrite_recovery_grants',
  'sms_enabled',
  'set_sms_enabled',
  'standby_pc',
  'set_standby_pc',
  'notification_routes',
  'save_notification_routes',
  'test_notification_route',
  'check_sms_health',
  'install_licence_file',
  'licence',
  'diagnostic_log',
  'check_for_update',
  'install_update',
  'check_library_update',
];

function kebab(command) {
  return command.replaceAll('_', '-');
}

function allowName(command) {
  return `allow-${kebab(command)}`;
}

function quotedCommands(source, startMarker, endMarker) {
  const start = source.indexOf(startMarker);
  const end = source.indexOf(endMarker, start + startMarker.length);
  if (start < 0 || end < 0) return [];
  return [...source.slice(start, end).matchAll(/"([a-z][a-z0-9_]*)"/g)].map((match) => match[1]);
}

function handlerCommands(source) {
  const start = source.indexOf('collect_commands![');
  const end = source.indexOf('])', start);
  if (start < 0 || end < 0) return [];
  return [...source.slice(start, end).matchAll(/^\s*([a-z][a-z0-9_]*),?\s*$/gm)].map((match) => match[1]);
}

function isolationCommands(source) {
  const start = source.indexOf('const ARGUMENTS = {');
  const end = source.indexOf('\n};', start);
  if (start < 0 || end < 0) return [];
  return [...source.slice(start, end).matchAll(/^  ([a-z][a-z0-9_]*):/gm)].map((match) => match[1]);
}

function permissionSets(toml) {
  const sets = new Map();
  let current = null;
  for (const line of toml.split('\n')) {
    const identifier = line.match(/^identifier = "([^"]+)"/);
    if (identifier) {
      current = identifier[1];
      sets.set(current, []);
      continue;
    }
    const permission = line.match(/^\s*"(allow-[a-z0-9-]+)",?\s*$/);
    if (current && permission) sets.get(current).push(permission[1]);
  }
  return sets;
}

function sameSet(left, right) {
  const leftSet = new Set(left);
  const rightSet = new Set(right);
  return (
    left.length === leftSet.size &&
    right.length === rightSet.size &&
    leftSet.size === rightSet.size &&
    [...leftSet].every((item) => rightSet.has(item))
  );
}

/// The capability faults in one tree, as sentences.
export function findViolations({
  commands,
  handler,
  isolation,
  sets,
  capabilities,
  configuredWindows,
  configuredCapabilities,
}) {
  const violations = [];
  if (commands.length === 0) violations.push('build.rs lists no command');
  if (!sameSet(commands, handler)) violations.push('the shell handler and build.rs name different commands');
  if (!sameSet(commands, isolation)) violations.push('the isolation hook and build.rs name different commands');

  const main = sets.get('main-window') ?? [];
  const polish = sets.get('polish-window') ?? [];
  const knownAllows = new Set(commands.map(allowName));
  for (const command of commands) {
    if (!main.includes(allowName(command))) {
      violations.push(`main-window lacks ${allowName(command)}`);
    }
  }
  for (const permission of [...main, ...polish]) {
    if (!knownAllows.has(permission)) violations.push(`a permission set names unknown ${permission}`);
  }
  for (const permission of polish) {
    if (!main.includes(permission)) violations.push(`polish-window has ${permission} that main-window lacks`);
  }
  for (const command of MAIN_ONLY) {
    if (polish.includes(allowName(command))) {
      violations.push(`polish-window may call ${command}`);
    }
  }

  const identifiers = new Set(capabilities.map((capability) => capability.identifier));
  for (const name of configuredCapabilities) {
    if (!identifiers.has(name)) violations.push(`tauri.conf.json names missing capability ${name}`);
  }
  for (const capability of capabilities) {
    if (!configuredCapabilities.includes(capability.identifier)) {
      violations.push(`capability ${capability.identifier} is not listed in tauri.conf.json`);
    }
    if (capability.permissions.length === 0) {
      violations.push(`capability ${capability.identifier} names no permission set`);
    }
    for (const permission of capability.permissions) {
      if (!sets.has(permission)) {
        violations.push(`capability ${capability.identifier} names ${permission}, which is not a permission set`);
      }
    }
    for (const window of capability.windows) {
      if (window === 'main' && !capability.permissions.includes('main-window')) {
        violations.push('the main window is not bound to main-window');
      }
    }
  }
  if (!configuredWindows.includes('main')) violations.push('tauri.conf.json does not open the main window');
  return violations;
}

function loadTree(root) {
  const desktop = join(root, 'apps/desktop');
  const srcTauri = join(desktop, 'src-tauri');
  const build = readFileSync(join(srcTauri, 'build.rs'), 'utf8');
  const capabilities = readdirSync(join(srcTauri, 'capabilities'))
    .filter((name) => name.endsWith('.json'))
    .map((name) => JSON.parse(readFileSync(join(srcTauri, 'capabilities', name), 'utf8')));
  const config = JSON.parse(readFileSync(join(srcTauri, 'tauri.conf.json'), 'utf8'));
  return {
    commands: quotedCommands(build, 'const COMMANDS: &[&str] = &[', '];'),
    handler: handlerCommands(readFileSync(join(srcTauri, 'src/shell.rs'), 'utf8')),
    isolation: isolationCommands(readFileSync(join(desktop, 'isolation/index.js'), 'utf8')),
    sets: permissionSets(readFileSync(join(srcTauri, 'permissions/windows.toml'), 'utf8')),
    capabilities,
    configuredWindows: (config.app?.windows ?? []).map((window) => window.label),
    configuredCapabilities: config.app?.security?.capabilities ?? [],
  };
}

function main() {
  const tree = loadTree(process.cwd());
  const violations = findViolations(tree);
  if (violations.length > 0) {
    console.error(`capabilities: ${violations.length} fault(s)`);
    for (const violation of violations) console.error(`  ${violation}`);
    process.exit(1);
  }
  console.log(`capabilities: ${tree.commands.length} commands, every window permission agrees`);
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) main();
