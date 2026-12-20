import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import test from "node:test";
import { buildCycloneDxAibom, parseAibomManifest } from "./export-aibom.mjs";

test("exports a valid CycloneDX 1.7 AIBOM from governance/ai_risk_manifest.yaml with pinned hashes", () => {
  const yaml = readFileSync(resolve("governance/ai_risk_manifest.yaml"), "utf8");
  const manifest = parseAibomManifest(yaml);
  assert.equal(manifest.specVersion, "1.7");
  assert.ok(manifest.components.length >= 10);

  const bom = buildCycloneDxAibom(manifest);
  assert.equal(bom.bomFormat, "CycloneDX");
  assert.equal(bom.specVersion, "1.7");

  const qwen = bom.components.find((c) => c["bom-ref"] === "model-qwen3-8b");
  assert.ok(qwen);
  assert.equal(qwen.hashes?.[0]?.alg, "SHA-256");
  assert.equal(qwen.hashes?.[0]?.content.length, 64);

  const bge = bom.components.find((c) => c["bom-ref"] === "model-bge-m3");
  assert.ok(bge);
  assert.equal(bge.licenses?.[0]?.license?.id, "MIT");
  assert.equal(bge.hashes?.[0]?.content.length, 64);
});
