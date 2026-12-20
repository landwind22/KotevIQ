#!/usr/bin/env node
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");

function unquote(value) {
  const s = value.trim();
  if ((s.startsWith('"') && s.endsWith('"')) || (s.startsWith("'") && s.endsWith("'"))) {
    return s.slice(1, -1);
  }
  return s;
}

/** Parses the structured `aibom_inventory` block from `governance/ai_risk_manifest.yaml`. */
export function parseAibomManifest(yamlText) {
  const lines = yamlText.split(/\r?\n/);
  let inInventory = false;
  let inComponents = false;
  let specVersion = "1.7";
  let asOf = null;
  let current = null;
  let foldedKey = null;
  const components = [];

  for (const raw of lines) {
    const trimmed = raw.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;

    if (!inInventory) {
      if (raw.startsWith("as_of:")) asOf = unquote(raw.slice("as_of:".length));
      if (trimmed === "aibom_inventory:") inInventory = true;
      continue;
    }

    if (!raw.startsWith(" ")) break;
    const indent = raw.length - raw.trimStart().length;

    if (foldedKey && indent >= 8) {
      current[foldedKey] = current[foldedKey] ? `${current[foldedKey]} ${trimmed}` : trimmed;
      continue;
    }
    foldedKey = null;

    if (indent === 2 && trimmed.startsWith("spec_version:")) {
      specVersion = unquote(trimmed.slice("spec_version:".length));
    } else if (indent === 2 && trimmed === "components:") {
      inComponents = true;
    } else if (inComponents && indent === 4 && trimmed.startsWith("- ")) {
      if (current) components.push(current);
      current = {};
      const rest = trimmed.slice(2);
      const colon = rest.indexOf(":");
      if (colon > 0) current[rest.slice(0, colon).trim()] = unquote(rest.slice(colon + 1));
    } else if (inComponents && current && indent === 6) {
      const colon = trimmed.indexOf(":");
      if (colon > 0) {
        const key = trimmed.slice(0, colon).trim();
        const val = trimmed.slice(colon + 1).trim();
        if (val === ">-" || val === ">") {
          current[key] = "";
          foldedKey = key;
        } else {
          current[key] = unquote(val);
        }
      }
    }
  }
  if (current) components.push(current);
  return { asOf, specVersion, components };
}

function licenseEntry(raw) {
  if (!raw || raw === "not-recorded") return [];
  if (/^[A-Za-z0-9.-]+$/.test(raw) && !raw.startsWith("LicenseRef-")) {
    return [{ license: { id: raw } }];
  }
  return [{ license: { name: raw } }];
}

/** Converts parsed manifest components into a CycloneDX 1.7 JSON document. */
export function buildCycloneDxAibom(manifest) {
  const timestamp = manifest.asOf ? `${manifest.asOf}T00:00:00Z` : "2026-12-20T00:00:00Z";
  return {
    bomFormat: "CycloneDX",
    specVersion: manifest.specVersion || "1.7",
    version: 1,
    metadata: {
      timestamp,
      component: {
        type: "application",
        name: "KotevIQ",
        "bom-ref": "koteviq-desktop",
      },
    },
    components: manifest.components.map((c) => {
      const comp = {
        type: c.type || "machine-learning-model",
        "bom-ref": c.bom_ref,
        name: c.name,
        version: c.version || "unpinned",
        description: c.role || undefined,
        supplier: c.supplier ? { name: c.supplier } : undefined,
        licenses: licenseEntry(c.licence),
      };
      if (c.hash?.startsWith("sha256:")) {
        comp.hashes = [{ alg: "SHA-256", content: c.hash.slice("sha256:".length) }];
      }
      if (c.note) {
        comp.properties = [{ name: "kotev:note", value: c.note }];
      }
      return comp;
    }),
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  const input = resolve(REPO_ROOT, process.argv[2] ?? "governance/ai_risk_manifest.yaml");
  const output = process.argv[3] ? resolve(REPO_ROOT, process.argv[3]) : null;
  const manifest = parseAibomManifest(readFileSync(input, "utf8"));
  if (manifest.components.length === 0) {
    console.error("export-aibom: no components found in aibom_inventory");
    process.exit(1);
  }
  const bom = buildCycloneDxAibom(manifest);
  const json = `${JSON.stringify(bom, null, 2)}\n`;
  if (output) {
    mkdirSync(dirname(output), { recursive: true });
    writeFileSync(output, json, "utf8");
  } else {
    process.stdout.write(json);
  }
}
