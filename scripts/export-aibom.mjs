#!/usr/bin/env node
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const CYCLONEDX_1_7_SCHEMA = "https://cyclonedx.org/schema/bom-1.7.schema.json";

function stripInlineComment(raw) {
  let inSingle = false;
  let inDouble = false;
  for (let i = 0; i < raw.length; i += 1) {
    const ch = raw[i];
    if (ch === "'" && !inDouble) inSingle = !inSingle;
    else if (ch === '"' && !inSingle) inDouble = !inDouble;
    else if (ch === "#" && !inSingle && !inDouble && (i === 0 || /\s/.test(raw[i - 1]))) {
      return raw.slice(0, i).trimEnd();
    }
  }
  return raw.trimEnd();
}

function unquote(value) {
  const s = stripInlineComment(value).trim();
  if ((s.startsWith('"') && s.endsWith('"')) || (s.startsWith("'") && s.endsWith("'"))) {
    return s.slice(1, -1);
  }
  return s;
}

function readWorkspaceVersion() {
  try {
    const cargoToml = readFileSync(resolve(REPO_ROOT, "Cargo.toml"), "utf8");
    const match = cargoToml.match(/^\s*version\s*=\s*"([^"]+)"/m);
    return match ? match[1] : "0.0.0";
  } catch {
    return "0.0.0";
  }
}

/** Deterministic RFC 9562 UUIDv8 URN derived from BOM content for reproducible builds. */
function deterministicSerialNumber(seed) {
  const hash = createHash("sha256").update(`koteviq-aibom:${seed}`).digest();
  hash[6] = (hash[6] & 0x0f) | 0x80;
  hash[8] = (hash[8] & 0x3f) | 0x80;
  const hex = hash.subarray(0, 16).toString("hex");
  return `urn:uuid:${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20, 32)}`;
}

/** Parses the structured `aibom_inventory` block from `governance/ai_risk_manifest.yaml`. */
export function parseAibomManifest(yamlText) {
  const lines = yamlText.split(/\r?\n/);
  let inInventory = false;
  let inComponents = false;
  let specVersion = "1.7";
  let asOf = null;
  let current = null;
  let blockScalar = null;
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

    if (blockScalar && indent >= 8) {
      const sep = blockScalar.mode === "literal" ? "\n" : " ";
      current[blockScalar.key] = current[blockScalar.key] ? `${current[blockScalar.key]}${sep}${trimmed}` : trimmed;
      continue;
    }
    blockScalar = null;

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
        const val = stripInlineComment(trimmed.slice(colon + 1)).trim();
        if (val === ">-" || val === ">") {
          current[key] = "";
          blockScalar = { key, mode: "folded" };
        } else if (val === "|-" || val === "|") {
          current[key] = "";
          blockScalar = { key, mode: "literal" };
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

function isShippedComponent(c) {
  const version = (c.version ?? "").toLowerCase();
  const hash = (c.hash ?? "").toLowerCase();
  const role = (c.role ?? "").toLowerCase();
  if (role.includes("retired") || role.includes("not shipped")) return false;
  if (version === "unpinned" || version === "unset" || version === "") return false;
  if (c.type === "machine-learning-model" && !hash.startsWith("sha256:")) return false;
  return true;
}

function buildModelCard(c) {
  const role = c.role || "local inference";
  const isEmbedding = role.toLowerCase().includes("embedding");
  const modelCard = {
    modelParameters: {
      approach: { type: isEmbedding ? "unsupervised" : "supervised" },
      task: isEmbedding ? "dense-text-embeddings" : "constrained-json-classification-and-drafting",
      modelArchitecture: c.name,
      inputs: [{ format: "text/plain" }],
      outputs: [{ format: isEmbedding ? "application/octet-stream" : "application/json" }],
    },
    considerations: {
      users: ["Bid Managers", "Department Leads", "Authority Key Holders"],
      useCases: [role],
      technicalLimitations: [
        "Runs strictly offline on 127.0.0.1; no tool-calling or autonomous status updates (C-10).",
        "All model outputs undergo deterministic 4-check verification and source-grounding gates (C-09).",
      ],
      ethicalConsiderations: [
        {
          name: "EU AI Act Art. 14/50 human oversight & transparency",
          mitigationStrategy:
            "Every AI suggestion is labelled in UI and DOCX tracked changes and requires explicit Authority approval.",
        },
      ],
    },
  };
  if (c.note) {
    modelCard.quantitativeAnalysis = {
      performanceMetrics: [{ type: "manifest-verification-note", value: c.note }],
    };
  }
  return modelCard;
}

/**
 * Converts parsed manifest components into a CycloneDX 1.7 (ECMA-424) AIBOM JSON document.
 * By default excludes retired and unpinned/unshipped candidates so release BOMs accurately
 * reflect shipped components.
 */
export function buildCycloneDxAibom(manifest, { includeCandidates = false } = {}) {
  const timestamp = manifest.asOf ? `${manifest.asOf}T00:00:00Z` : "2026-12-20T00:00:00Z";
  const selected = includeCandidates ? manifest.components : manifest.components.filter(isShippedComponent);
  const components = selected.map((c) => {
    const type = c.type || "machine-learning-model";
    const comp = {
      type,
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
    if (type === "machine-learning-model") {
      comp.modelCard = buildModelCard(c);
    }
    if (c.note) {
      comp.properties = [{ name: "kotev:note", value: c.note }];
    }
    return comp;
  });

  const seed = `${timestamp}:${components.map((c) => `${c["bom-ref"]}@${c.version}`).join(",")}`;
  return {
    $schema: CYCLONEDX_1_7_SCHEMA,
    bomFormat: "CycloneDX",
    specVersion: manifest.specVersion || "1.7",
    serialNumber: deterministicSerialNumber(seed),
    version: 1,
    metadata: {
      timestamp,
      tools: {
        components: [
          {
            type: "application",
            name: "kotev-export-aibom",
            version: "1.0.0",
          },
        ],
      },
      component: {
        type: "application",
        name: "KotevIQ",
        version: readWorkspaceVersion(),
        "bom-ref": "koteviq-desktop",
      },
    },
    components,
    dependencies: [
      {
        ref: "koteviq-desktop",
        dependsOn: components.map((c) => c["bom-ref"]),
      },
    ],
  };
}

const WORKER_WEIGHT_RE = /\.(?:safetensors|onnx)$/i;

/**
 * Verifies bidirectional hash and basename parity between `worker/models.json` weights and shipped
 * worker-weight entries in `aibom_inventory`.
 */
export function verifyWorkerModelsMatchManifest(workerModels, manifest) {
  const shippedWeights = manifest.components.filter(
    (c) =>
      isShippedComponent(c) &&
      c.type === "machine-learning-model" &&
      typeof c.name === "string" &&
      WORKER_WEIGHT_RE.test(c.name),
  );
  const manifestByHash = new Map();
  for (const comp of shippedWeights) {
    const hash = comp.hash.slice("sha256:".length).toLowerCase();
    const fileName = comp.name.split(/\s+/).pop().toLowerCase();
    const existing = manifestByHash.get(hash);
    if (existing) {
      throw new Error(`ai_risk_manifest.yaml duplicate hash ${hash} for ${existing} and ${fileName}`);
    }
    manifestByHash.set(hash, fileName);
  }
  const weightEntries = workerModels.filter(
    (m) => typeof m.path === "string" && WORKER_WEIGHT_RE.test(m.path),
  );
  const workerByHash = new Map();
  const missing = [];
  const nameMismatch = [];
  for (const entry of weightEntries) {
    const hash = String(entry.sha256).toLowerCase();
    const baseName = entry.path.split("/").pop().toLowerCase();
    const existing = workerByHash.get(hash);
    if (existing) {
      throw new Error(`worker/models.json duplicate hash ${hash} for ${existing} and ${baseName}`);
    }
    workerByHash.set(hash, baseName);
    const expectedName = manifestByHash.get(hash);
    if (!expectedName) {
      missing.push(entry.path);
    } else if (expectedName !== baseName) {
      nameMismatch.push(`${entry.path} (manifest: ${expectedName})`);
    }
  }
  const stale = shippedWeights
    .filter((c) => !workerByHash.has(c.hash.slice("sha256:".length).toLowerCase()))
    .map((c) => c.name);
  if (missing.length > 0 || nameMismatch.length > 0 || stale.length > 0) {
    const parts = [];
    if (missing.length > 0) parts.push(`missing from ai_risk_manifest.yaml: ${missing.join(", ")}`);
    if (nameMismatch.length > 0) parts.push(`name mismatch: ${nameMismatch.join(", ")}`);
    if (stale.length > 0) parts.push(`extra in ai_risk_manifest.yaml: ${stale.join(", ")}`);
    throw new Error(`worker/models.json drift — ${parts.join("; ")}`);
  }
  return weightEntries.length;
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  const args = process.argv.slice(2);
  const includeCandidates = args.includes("--include-candidates");
  const positional = args.filter((a) => !a.startsWith("--"));
  const defaultManifestPath = resolve(REPO_ROOT, "governance/ai_risk_manifest.yaml");
  const input = resolve(REPO_ROOT, positional[0] ?? "governance/ai_risk_manifest.yaml");
  const output = positional[1] ? resolve(REPO_ROOT, positional[1]) : null;
  const manifest = parseAibomManifest(readFileSync(input, "utf8"));
  if (manifest.components.length === 0) {
    console.error("export-aibom: no components found in aibom_inventory");
    process.exit(1);
  }
  const workerModelsPath = resolve(REPO_ROOT, "worker/models.json");
  if (input === defaultManifestPath) {
    verifyWorkerModelsMatchManifest(JSON.parse(readFileSync(workerModelsPath, "utf8")), manifest);
  }
  const bom = buildCycloneDxAibom(manifest, { includeCandidates });
  const json = `${JSON.stringify(bom, null, 2)}\n`;
  if (output) {
    mkdirSync(dirname(output), { recursive: true });
    writeFileSync(output, json, "utf8");
  } else {
    process.stdout.write(json);
  }
}
