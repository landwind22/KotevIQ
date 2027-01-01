import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import axe from "axe-core";
import { I18nextProvider } from "react-i18next";
import { describe, expect, it } from "vitest";
import { createApi } from "../bindings/api";
import { memoryCore, sampleWorld } from "../bindings/memory";
import { type HeritageHit, HeritageSearch } from "../bindings/schema";
import { CoreProvider } from "./core";
import { HeritageHitRow } from "./heritage-hit";
import { createI18n } from "./i18n";

function baseHit(overrides: Partial<HeritageHit> = {}): HeritageHit {
  return HeritageSearch.shape.hits.element.parse({
    hit_id: "01a0c47e-32c5-76c5-8000-0000002dc6c5",
    title: "ISO-9001-scan.pdf",
    excerpt: "Valid ISO 9001 certificate for pipeline construction.",
    ownership: "ours",
    doc_date: "2026-03-10",
    expires_on: "2029-03-10",
    age: [],
    flags: [],
    other_clients: [],
    is_file_held: false,
    is_held: false,
    page: 1,
    rrf_score_bp: 9200,
    lexical_rank: 1,
    semantic_rank: null,
    content_hash: "4".repeat(64),
    passage_hash: "5".repeat(64),
    ocr_used: false,
    ocr_confidence: null,
    rated_useful: null,
    rated_forgotten: null,
    ...overrides,
  });
}

function renderHit(hit: HeritageHit, lng: "en" | "fr" = "en") {
  const { transport } = memoryCore(sampleWorld());
  const api = createApi(transport);
  const queryClient = new QueryClient();
  return render(
    <I18nextProvider i18n={createI18n(lng)}>
      <CoreProvider api={api}>
        <QueryClientProvider client={queryClient}>
          <main>
            <ul>
              <HeritageHitRow hit={hit} />
            </ul>
          </main>
        </QueryClientProvider>
      </CoreProvider>
    </I18nextProvider>,
  );
}

describe("HeritageHitRow OCR provenance badges", () => {
  it("hides OCR badges on native digital documents", () => {
    renderHit(baseHit());
    expect(screen.queryByText(/OCR/)).toBeNull();
  });

  it("shows neutral OCR confidence badge when confidence meets threshold", () => {
    renderHit(baseHit({ ocr_used: true, ocr_confidence: 91 }));
    expect(screen.getByText("OCR 91%")).toBeTruthy();
    expect(screen.queryByText(/low-confidence scan/i)).toBeNull();
  });

  it("warns with verification hint on low-confidence scans and passes axe checks", async () => {
    renderHit(baseHit({ ocr_used: true, ocr_confidence: 74 }));
    expect(screen.getByText("Low OCR confidence (74%)")).toBeTruthy();
    expect(screen.getByText(/Verify figures, dates, and codes against the original file/i)).toBeTruthy();
    const results = await axe.run(document.body);
    expect(results.violations).toEqual([]);
  });

  it("renders superseded_policy age badge in English and passes axe checks", async () => {
    renderHit(baseHit({ age: ["superseded_policy"] }), "en");
    expect(screen.getByText("Newer version of this policy on this PC")).toBeTruthy();
    const results = await axe.run(document.body);
    expect(results.violations).toEqual([]);
  });

  it("renders superseded_policy age badge in French and passes axe checks", async () => {
    renderHit(baseHit({ age: ["superseded_policy"] }), "fr");
    expect(screen.getByText("Version plus récente de cette politique sur ce PC")).toBeTruthy();
    const results = await axe.run(document.body);
    expect(results.violations).toEqual([]);
  });
});
