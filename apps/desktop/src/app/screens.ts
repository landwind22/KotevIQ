import type { Role } from "../bindings/schema";

export type Screen = "desk" | "my-section" | "readiness" | "final-polish" | "alerts" | "operations" | "pilot-metrics";

/**
 * Which screens each key may open; the first is home. A department lead sees only their own sections.
 * For the other two the link to a section shows only on a tender where they own one.
 */
export const SCREENS_BY_ROLE: Record<Role, readonly [Screen, ...Screen[]]> = {
  authority: ["desk", "my-section", "readiness", "final-polish", "alerts", "operations", "pilot-metrics"],
  bid_manager: ["desk", "my-section", "readiness", "alerts", "operations"],
  department_lead: ["my-section"],
};

/** The roles that see what belongs to the organisation rather than to one tender. */
export const RUNS_THE_BID: readonly Role[] = ["authority", "bid_manager"];

export const SCREEN_LABEL = {
  desk: "nav.desk",
  "my-section": "nav.mySection",
  readiness: "nav.readiness",
  "final-polish": "nav.finalPolish",
  alerts: "nav.alerts",
  operations: "nav.operations",
  "pilot-metrics": "nav.pilotMetrics",
} as const satisfies Record<Screen, string>;
