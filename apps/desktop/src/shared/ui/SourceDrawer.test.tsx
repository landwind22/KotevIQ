import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import axe from "axe-core";
import { I18nextProvider } from "react-i18next";
import { describe, expect, it, vi } from "vitest";
import { type Api, CoreRefusal, createApi } from "../../bindings/api";
import { ids, memoryCore, sampleWorld } from "../../bindings/memory";
import { DocId, ReqId, type SourcePage } from "../../bindings/schema";
import { CoreProvider } from "../core";
import { createI18n } from "../i18n";
import { SourceClauseButton } from "./SourceDrawer";

const PNG_B64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

function scannedSourcePage(): SourcePage {
  return {
    doc_id: DocId.parse(ids.doc.itt),
    file_name: "Scanned ITT.pdf",
    kind: "main",
    sha256: "a".repeat(64),
    page: 1,
    total_pages: 4,
    readability: { pages_scanned: 4, pages_unreadable: 0, password_protected: false, ocr_confidence: 76 },
    page_text: "4.1 The Contractor shall meet IS0 45OO1 and post USD 5,OOO.",
    page_kind: "scan",
    page_ocr_used: true,
    page_ocr_confidence: 74,
    can_render_crop: true,
    clauses: [
      {
        req_id: ReqId.parse(ids.req.iso45001),
        clause_ref: "4.1",
        quote: "The Contractor shall meet IS0 45OO1 and post USD 5,OOO.",
        counts: true,
        is_gate: true,
        status: "not_met",
        review_reasons: ["ocr_text", "low_ocr_confidence", "critical_field_lookalike"],
        critical_fields: [
          { kind: "part_or_standard_code", value: "IS0 45OO1", lookalike: true },
          { kind: "monetary_or_percentage", value: "USD 5,OOO", lookalike: true },
        ],
        crop_bbox: [1_000, 2_000, 8_000, 3_500],
      },
    ],
  };
}

function renderDrawer(api: Api) {
  return render(
    <I18nextProvider i18n={createI18n("en")}>
      <CoreProvider api={api}>
        <SourceClauseButton docId={DocId.parse(ids.doc.itt)} page={1} label="Open clause 4.1" />
      </CoreProvider>
    </I18nextProvider>,
  );
}

describe("SourceDrawer OCR review and crop inspector", () => {
  it("shows provenance, look-alike flags, and renders/toggles/closes a local source crop cleanly", async () => {
    const base = memoryCore(sampleWorld());
    const openSource = vi.fn().mockResolvedValue(scannedSourcePage());
    const renderSourceCrop = vi.fn().mockResolvedValue({
      doc_id: DocId.parse(ids.doc.itt),
      page: 1,
      bbox: [1_000, 2_000, 8_000, 3_500],
      width: 640,
      height: 120,
      sha256: "b".repeat(64),
      png_base64: PNG_B64,
    });
    const api: Api = {
      ...createApi(base.transport),
      openSource,
      renderSourceCrop,
    };

    const user = userEvent.setup();
    renderDrawer(api);
    await user.click(screen.getByRole("button", { name: "Open clause 4.1" }));

    expect(await screen.findByText("Scanned page (OCR)")).toBeTruthy();
    expect(screen.getByText("Page OCR confidence: 74%")).toBeTruthy();
    expect(screen.getByText("Possible OCR look-alike in critical field")).toBeTruthy();
    expect(screen.getByText("IS0 45OO1")).toBeTruthy();
    expect(screen.getAllByText("Check 0/O, 1/I")).toHaveLength(2);
    expect(screen.getByRole("status")).toBeTruthy();
    expect(screen.getAllByRole("alert").length).toBeGreaterThanOrEqual(2);

    await user.click(screen.getByRole("button", { name: "Inspect source crop" }));
    await waitFor(() =>
      expect(renderSourceCrop).toHaveBeenCalledWith({
        docId: ids.doc.itt,
        page: 1,
        bbox: [1_000, 2_000, 8_000, 3_500],
        maxWidth: 960,
      }),
    );

    const img = await screen.findByRole("img", { name: "Cropped view of page 1" });
    expect(img.getAttribute("src")).toBe(`data:image/png;base64,${PNG_B64}`);
    expect(img.className).toContain("max-w-full");

    await user.click(screen.getByRole("button", { name: "100% size" }));
    expect(img.className).toContain("max-w-none");

    const results = await axe.run(document.body);
    expect(results.violations).toEqual([]);

    await user.click(screen.getByRole("button", { name: "Close crop" }));
    expect(screen.queryByRole("img", { name: "Cropped view of page 1" })).toBeNull();
  });

  it("ignores duplicate crop clicks while a render is in flight and exposes aria-busy", async () => {
    const base = memoryCore(sampleWorld());
    let resolveCrop!: (value: {
      doc_id: ReturnType<typeof DocId.parse>;
      page: number;
      bbox: [number, number, number, number];
      width: number;
      height: number;
      sha256: string;
      png_base64: string;
    }) => void;
    const renderSourceCrop = vi.fn().mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveCrop = resolve;
        }),
    );
    const api: Api = {
      ...createApi(base.transport),
      openSource: vi.fn().mockResolvedValue(scannedSourcePage()),
      renderSourceCrop,
    };
    const user = userEvent.setup();
    renderDrawer(api);
    await user.click(screen.getByRole("button", { name: "Open clause 4.1" }));
    const cropButton = await screen.findByRole("button", { name: "Inspect source crop" });
    const fullPageButton = screen.getByRole("button", { name: "Inspect full page" });
    await user.click(cropButton);
    expect(cropButton.getAttribute("aria-busy")).toBe("true");
    expect(cropButton.getAttribute("aria-disabled")).toBe("true");
    expect(fullPageButton.getAttribute("aria-busy")).toBe("true");
    expect(fullPageButton.getAttribute("aria-disabled")).toBe("true");
    await user.click(cropButton);
    await user.click(fullPageButton);
    expect(renderSourceCrop).toHaveBeenCalledTimes(1);

    resolveCrop({
      doc_id: DocId.parse(ids.doc.itt),
      page: 1,
      bbox: [1_000, 2_000, 8_000, 3_500],
      width: 640,
      height: 120,
      sha256: "b".repeat(64),
      png_base64: PNG_B64,
    });
    expect(await screen.findByRole("img", { name: "Cropped view of page 1" })).toBeTruthy();
    expect(cropButton.getAttribute("aria-busy")).toBe("false");
    expect(cropButton.getAttribute("aria-disabled")).toBe("false");
  });

  it("shows a conflict error alert when the local file hash changed before crop rendering", async () => {
    const base = memoryCore(sampleWorld());
    const api: Api = {
      ...createApi(base.transport),
      openSource: vi.fn().mockResolvedValue(scannedSourcePage()),
      renderSourceCrop: vi.fn().mockRejectedValue(new CoreRefusal("render_source_crop", "conflict")),
    };
    const user = userEvent.setup();
    renderDrawer(api);
    await user.click(screen.getByRole("button", { name: "Open clause 4.1" }));
    await user.click(await screen.findByRole("button", { name: "Inspect source crop" }));
    expect(await screen.findByText("The local file changed after it was added, so the crop was refused.")).toBeTruthy();
  });
});
