import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import test from "node:test";
import { buildCycloneDxAibom, parseAibomManifest, verifyWorkerModelsMatchManifest } from "./export-aibom.mjs";

const UUID_URN_RE = /^urn:uuid:[0-9a-f]{8}-[0-9a-f]{4}-8[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
const SHA256_RE = /^[0-9a-f]{64}$/;

test("exports a schema-compliant CycloneDX 1.7 release AIBOM with modelCards and excludes retired/unpinned models", () => {
  const yaml = readFileSync(resolve("governance/ai_risk_manifest.yaml"), "utf8");
  const manifest = parseAibomManifest(yaml);
  assert.equal(manifest.specVersion, "1.7");
  assert.ok(manifest.components.length >= 10);

  const bom = buildCycloneDxAibom(manifest);
  assert.equal(bom.$schema, "https://cyclonedx.org/schema/bom-1.7.schema.json");
  assert.equal(bom.bomFormat, "CycloneDX");
  assert.equal(bom.specVersion, "1.7");
  assert.match(bom.serialNumber, UUID_URN_RE);
  assert.equal(bom.version, 1);
  assert.ok(bom.metadata.tools?.components?.length >= 1);
  assert.equal(bom.metadata.component["bom-ref"], "koteviq-desktop");
  assert.equal(bom.dependencies?.[0]?.ref, "koteviq-desktop");
  assert.deepEqual(
    bom.dependencies[0].dependsOn,
    bom.components.map((c) => c["bom-ref"]),
  );

  assert.equal(
    bom.components.find((c) => c["bom-ref"] === "model-embeddinggemma-300m"),
    undefined,
  );
  assert.equal(
    bom.components.find((c) => c.version === "unpinned"),
    undefined,
  );

  const qwen = bom.components.find((c) => c["bom-ref"] === "model-qwen3-8b");
  assert.ok(qwen);
  assert.equal(qwen.hashes?.[0]?.alg, "SHA-256");
  assert.match(qwen.hashes?.[0]?.content ?? "", SHA256_RE);
  assert.ok(qwen.modelCard?.modelParameters?.task);
  assert.ok(qwen.modelCard?.quantitativeAnalysis?.performanceMetrics?.length >= 1);
  assert.ok(qwen.modelCard?.considerations?.ethicalConsiderations?.length >= 1);

  const bge = bom.components.find((c) => c["bom-ref"] === "model-bge-m3");
  assert.ok(bge);
  assert.equal(bge.licenses?.[0]?.license?.id, "MIT");
  assert.match(bge.hashes?.[0]?.content ?? "", SHA256_RE);
  assert.equal(bge.modelCard?.modelParameters?.task, "dense-text-embeddings");

  assert.equal(buildCycloneDxAibom(manifest).serialNumber, bom.serialNumber);

  const full = buildCycloneDxAibom(manifest, { includeCandidates: true });
  assert.ok(full.components.some((c) => c["bom-ref"] === "model-embeddinggemma-300m"));
});

test("parseAibomManifest handles literal scalars and inline comments", () => {
  const sample = `
as_of: 2026-12-20 # date
aibom_inventory:
  spec_version: "1.7"
  components:
    - bom_ref: model-test
      type: machine-learning-model
      name: TestModel.gguf # inline comment
      role: generation
      supplier: TestCo
      licence: MIT
      version: v1.0.0
      hash: sha256:${"a".repeat(64)}
      note: |-
        line one
        line two
`;
  const parsed = parseAibomManifest(sample);
  assert.equal(parsed.asOf, "2026-12-20");
  assert.equal(parsed.components[0].name, "TestModel.gguf");
  assert.equal(parsed.components[0].note, "line one\nline two");
});

test("verifyWorkerModelsMatchManifest confirms bidirectional worker/models.json parity and rejects drift", () => {
  const manifest = parseAibomManifest(readFileSync(resolve("governance/ai_risk_manifest.yaml"), "utf8"));
  const workerModels = JSON.parse(readFileSync(resolve("worker/models.json"), "utf8"));
  assert.ok(verifyWorkerModelsMatchManifest(workerModels, manifest) >= 5);

  const tampered = [{ path: "RapidOcr/fake.onnx", sha256: "f".repeat(64) }];
  assert.throws(() => verifyWorkerModelsMatchManifest(tampered, manifest), /missing from ai_risk_manifest\.yaml/);

  const wrongName = workerModels.map((entry, idx) =>
    idx === 2 ? { ...entry, path: "docling-project--docling-layout-heron/renamed.safetensors" } : entry,
  );
  assert.throws(() => verifyWorkerModelsMatchManifest(wrongName, manifest), /name mismatch/);

  const staleManifest = {
    ...manifest,
    components: [
      ...manifest.components,
      {
        bom_ref: "model-stale-worker",
        type: "machine-learning-model",
        name: "stale_weight.onnx",
        role: "old OCR model",
        version: "v1.0.0",
        hash: `sha256:${"e".repeat(64)}`,
      },
    ],
  };
  assert.throws(() => verifyWorkerModelsMatchManifest(workerModels, staleManifest), /extra in ai_risk_manifest\.yaml/);

  const unpinnedIgnored = {
    ...manifest,
    components: [
      ...manifest.components,
      {
        bom_ref: "model-candidate-worker",
        type: "machine-learning-model",
        name: "candidate_weight.onnx",
        role: "not shipped",
        version: "unpinned",
        hash: "unset",
      },
    ],
  };
  assert.ok(verifyWorkerModelsMatchManifest(workerModels, unpinnedIgnored) >= 5);

  const dupWorker = [
    ...workerModels,
    { path: "RapidOcr/dup/PP-OCRv6_det_small.onnx", sha256: workerModels[5].sha256 },
  ];
  assert.throws(() => verifyWorkerModelsMatchManifest(dupWorker, manifest), /duplicate hash/);
});
