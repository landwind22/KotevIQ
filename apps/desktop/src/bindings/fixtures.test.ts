import { describe, expect, it } from "vitest";
import { z } from "zod";
import alertsDelivery from "./fixtures/alerts_delivery.json";
import authorityDesk from "./fixtures/authority_desk.json";
import authorityDeskDoubted from "./fixtures/authority_desk_doubted.json";
import authorityDeskReleased from "./fixtures/authority_desk_released.json";
import blindSheets from "./fixtures/blind_sheets.json";
import changeTrace from "./fixtures/change_trace.json";
import changeTraceBidManager from "./fixtures/change_trace_bid_manager.json";
import draftOutcomes from "./fixtures/draft_outcomes.json";
import errors from "./fixtures/errors.json";
import finalPolish from "./fixtures/final_polish.json";
import heritageFolders from "./fixtures/heritage_folders.json";
import heritageSearch from "./fixtures/heritage_search.json";
import heritageSearchInTheLibrary from "./fixtures/heritage_search_in_the_library.json";
import installedLibrary from "./fixtures/installed_library.json";
import layoutCheck from "./fixtures/layout_check.json";
import mySection from "./fixtures/my_section.json";
import mySectionDoubted from "./fixtures/my_section_doubted.json";
import mySectionReleased from "./fixtures/my_section_released.json";
import mySectionWithoutAText from "./fixtures/my_section_without_a_text.json";
import offeredPassages from "./fixtures/offered_passages.json";
import operationsOverview from "./fixtures/operations_overview.json";
import organisationNames from "./fixtures/organisation_names.json";
import pilotMetrics from "./fixtures/pilot_metrics.json";
import pilotMetricsScored from "./fixtures/pilot_metrics_scored.json";
import provenSetArchive from "./fixtures/proven_set_archive.json";
import readinessDetail from "./fixtures/readiness_detail.json";
import session from "./fixtures/session.json";
import sourcePage from "./fixtures/source_page.json";
import syncStatus from "./fixtures/sync_status.json";
import thisPc from "./fixtures/this_pc.json";
import {
  AlertsDelivery,
  AuthorityDesk,
  BlindSheet,
  ChangeTrace,
  CommandError,
  DraftOutcome,
  FinalPolish,
  HandedOver,
  HeritageFolders,
  HeritageSearch,
  InstalledLibrary,
  LayoutCheck,
  OfferedPassages,
  OperationsOverview,
  OrganisationNames,
  PilotMetrics,
  ReadinessDetail,
  SectionWorkspace,
  Session,
  SourcePage,
  SyncStatus,
  ThisPc,
} from "./schema";

// The Rust test apps/desktop/src-tauri/tests/contract.rs writes these files from real replies
// of the core and fails when they drift, so a pass here means both sides agree.
const replies: [string, z.ZodType, unknown][] = [
  ["session", Session, session],
  ["sync_status", SyncStatus, syncStatus],
  ["authority_desk", AuthorityDesk, authorityDesk],
  ["authority_desk_doubted", AuthorityDesk, authorityDeskDoubted],
  ["authority_desk_released", AuthorityDesk, authorityDeskReleased],
  ["my_section", SectionWorkspace, mySection],
  ["my_section_doubted", SectionWorkspace, mySectionDoubted],
  ["my_section_released", SectionWorkspace, mySectionReleased],
  ["my_section_without_a_text", SectionWorkspace, mySectionWithoutAText],
  ["this_pc", ThisPc, thisPc],
  ["errors", z.array(CommandError), errors],
  ["source_page", SourcePage, sourcePage],
  ["readiness_detail", ReadinessDetail, readinessDetail],
  ["final_polish", FinalPolish, finalPolish],
  ["change_trace", ChangeTrace, changeTrace],
  ["change_trace_bid_manager", ChangeTrace, changeTraceBidManager],
  ["draft_outcomes", z.array(DraftOutcome), draftOutcomes],
  ["alerts_delivery", AlertsDelivery, alertsDelivery],
  ["pilot_metrics", PilotMetrics, pilotMetrics],
  ["pilot_metrics_scored", PilotMetrics, pilotMetricsScored],
  ["blind_sheets", z.array(BlindSheet), blindSheets],
  ["heritage_folders", HeritageFolders, heritageFolders],
  ["heritage_search", HeritageSearch, heritageSearch],
  ["heritage_search_in_the_library", HeritageSearch, heritageSearchInTheLibrary],
  ["installed_library", InstalledLibrary, installedLibrary],
  ["layout_check", LayoutCheck, layoutCheck],
  ["offered_passages", OfferedPassages, offeredPassages],
  ["operations_overview", OperationsOverview, operationsOverview],
  ["organisation_names", OrganisationNames, organisationNames],
  ["proven_set_archive", z.array(HandedOver), provenSetArchive],
];

describe("the Rust core's committed replies", () => {
  it.each(replies)("parses %s with the contract", (_, schema, reply) => {
    const parsed = schema.safeParse(reply);
    expect(parsed.success ? [] : parsed.error.issues).toEqual([]);
  });

  it("fr_41_shows_the_blocked_tender_with_the_score_the_core_computed", () => {
    const desk = AuthorityDesk.parse(authorityDesk);
    expect(desk.readiness.blocked).toBe(true);
    const hse = desk.readiness.sections.find((s) => s.section_id === mySection.section.section_id);
    expect(hse).toMatchObject({ score: { basis_points: 7500, band: "go" }, gate_open: 1 });
  });

  it("c_05_gives_the_lead_the_same_score_lines_the_desk_shows_for_their_section", () => {
    const desk = AuthorityDesk.parse(authorityDesk);
    const workspace = SectionWorkspace.parse(mySection);
    const hse = desk.readiness.sections.find((s) => s.section_id === workspace.section.section_id);
    expect(workspace.readiness).toEqual(hse);
    expect(workspace.readiness.lines.filter((l) => l.blocks_gate)).toHaveLength(1);
  });
});
