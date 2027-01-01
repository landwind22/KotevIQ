import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import axe from "axe-core";
import { Suspense } from "react";
import { I18nextProvider } from "react-i18next";
import { describe, expect, it } from "vitest";
import { createApi } from "../bindings/api";
import { memoryCore, sampleWorld } from "../bindings/memory";
import { type AlertDetail, InAppAlert, PlainDate, TzName, UtcMillis } from "../bindings/schema";
import { CoreProvider } from "./core";
import { createI18n } from "./i18n";
import { InAppAlerts } from "./in-app-alerts";

const NOW = UtcMillis.parse(Date.parse("2027-02-26T09:00:00Z"));
const DUE = UtcMillis.parse(Date.parse("2027-03-10T15:00:00Z"));
const LAGOS = TzName.parse("Africa/Lagos");

const ALL_STRUCTURED: readonly { code: string; detail: AlertDetail }[] = [
  { code: "N-01", detail: { kind: "deadline_reminder" } },
  { code: "N-02", detail: { kind: "deadline_confirmed", tender_title: "Lot 2" } },
  { code: "N-02", detail: { kind: "deadline_updated", tender_title: "Lot 2" } },
  { code: "N-03", detail: { kind: "milestone_reminder", milestone: "HSE Review" } },
  { code: "N-03", detail: { kind: "milestone_reminder", milestone: null } },
  { code: "N-05", detail: { kind: "section_published", department: "hse" } },
  { code: "N-06", detail: { kind: "readiness_changed", from: "no_go", to: "intermediate", blocked: true } },
  { code: "N-06", detail: { kind: "readiness_changed", from: "intermediate", to: "go", blocked: false } },
  { code: "N-07", detail: { kind: "mandatory_gate_open" } },
  { code: "N-08", detail: { kind: "addendum_updated", added: 2, changed: 1, removed: 0 } },
  { code: "N-09", detail: { kind: "missing_item_due", brief: "ISO 45001", due_at: DUE, due_tz: LAGOS } },
  { code: "N-10", detail: { kind: "release_approved", tender_title: "Lot 2", release: { round: 1, insertions: 1 } } },
  { code: "N-10", detail: { kind: "release_approved", tender_title: "Lot 2", release: null } },
  { code: "N-11", detail: { kind: "review_release", tender_title: "Lot 2" } },
  { code: "N-12", detail: { kind: "with_authority" } },
  { code: "N-13", detail: { kind: "key_rotated_here" } },
  { code: "N-13", detail: { kind: "tender_key_epoch", epoch: 2 } },
  { code: "N-13", detail: { kind: "person_removed" } },
  { code: "N-13", detail: { kind: "key_handed_over" } },
  { code: "N-14", detail: { kind: "licence_expiring", days_left: 1 } },
  { code: "N-14", detail: { kind: "licence_expiring", days_left: 7 } },
  { code: "N-14", detail: { kind: "licence_expired" } },
  { code: "N-15", detail: { kind: "indexing_finished", files_indexed: 1, files_locked: 0 } },
  { code: "N-15", detail: { kind: "indexing_finished", files_indexed: 14, files_locked: 2 } },
  {
    code: "N-18",
    detail: {
      kind: "retention_ending",
      tender_title: "Lot 2",
      ends_on: PlainDate.parse("2027-05-02"),
      auto_delete: true,
    },
  },
  {
    code: "N-18",
    detail: {
      kind: "retention_ending",
      tender_title: "Lot 2",
      ends_on: PlainDate.parse("2027-05-02"),
      auto_delete: false,
    },
  },
  {
    code: "N-20",
    detail: { kind: "evidence_expiring", clause_ref: "4.1", expires_on: PlainDate.parse("2027-04-01") },
  },
  {
    code: "N-20",
    detail: { kind: "evidence_expiring", clause_ref: null, expires_on: PlainDate.parse("2027-04-01") },
  },
];

function renderAlerts(alerts: InAppAlert[], lng: "en" | "fr") {
  const world = sampleWorld();
  const { transport } = memoryCore(world);
  const api = createApi(transport);
  const i18n = createI18n(lng);
  const missingKeys: string[] = [];
  i18n.on("missingKey", (_lngs, _ns, key) => missingKeys.push(key));
  const rendered = render(
    <I18nextProvider i18n={i18n}>
      <CoreProvider api={api}>
        <QueryClientProvider client={new QueryClient()}>
          <Suspense fallback={null}>
            <main>
              <InAppAlerts alerts={alerts} lng={lng} />
            </main>
          </Suspense>
        </QueryClientProvider>
      </CoreProvider>
    </I18nextProvider>,
  );
  return { ...rendered, missingKeys };
}

describe("InAppAlerts structured rendering (G-23)", () => {
  it.each(["en", "fr"] as const)(
    "renders every structured AlertDetail variant in %s without lang=en and passes axe",
    async (lng) => {
      const alerts = ALL_STRUCTURED.map((item) => InAppAlert.parse({ ...item, created_at: NOW }));
      const { container, missingKeys } = renderAlerts(alerts, lng);
      expect(await screen.findAllByRole("listitem")).toHaveLength(ALL_STRUCTURED.length);
      expect(missingKeys).toEqual([]);
      expect(container.querySelectorAll('[lang="en"]')).toHaveLength(0);
      if (lng === "fr") {
        expect(screen.getByText(/La licence expire dans 1\sjour/)).toBeTruthy();
        expect(screen.getByText(/La licence expire dans 7\sjours/)).toBeTruthy();
        expect(screen.getByText(/ajouts\s: 2, modifications\s: 1, retraits\s: 0/)).toBeTruthy();
        expect(screen.getByText(/deux parts de récupération/)).toBeTruthy();
      } else {
        expect(screen.getByText("Licence expires in 1 day")).toBeTruthy();
        expect(screen.getByText("Licence expires in 7 days")).toBeTruthy();
      }
      const results = await axe.run(document.body);
      expect(results.violations).toEqual([]);
    },
  );

  it("marks only legacy pre-Migration-0038 rows with lang=en", async () => {
    const alerts = [
      InAppAlert.parse({ code: "N-07", detail: { kind: "mandatory_gate_open" }, created_at: NOW }),
      InAppAlert.parse({ code: "N-07", detail: { kind: "legacy", summary: "Old English row" }, created_at: NOW }),
    ];
    const { container } = renderAlerts(alerts, "fr");
    expect(await screen.findByText("Old English row")).toBeTruthy();
    const english = container.querySelectorAll('[lang="en"]');
    expect(english).toHaveLength(1);
    expect(english[0]?.textContent).toBe("Old English row");
  });
});
