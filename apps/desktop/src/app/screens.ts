import type { Role } from "../bindings/schema";

export type Screen = "desk" | "my-section" | "readiness" | "final-polish" | "alerts" | "operations" | "pilot-metrics";

/** Which screens each key may open; the first is home. A department lead sees only their own section. */
export const SCREENS_BY_ROLE: Record<Role, readonly [Screen, ...Screen[]]> = {
  authority: ["desk", "readiness", "final-polish", "alerts", "operations", "pilot-metrics"],
  bid_manager: ["desk", "readiness", "operations"],
  department_lead: ["my-section"],
};

export const SCREEN_LABEL = {
  desk: "nav.desk",
  "my-section": "nav.mySection",
  readiness: "nav.readiness",
  "final-polish": "nav.finalPolish",
  alerts: "nav.alerts",
  operations: "nav.operations",
  "pilot-metrics": "nav.pilotMetrics",
} as const satisfies Record<Screen, string>;
