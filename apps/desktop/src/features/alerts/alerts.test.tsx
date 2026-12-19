import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { ids } from "../../bindings/memory";
import { buildScenarioWorld } from "../../bindings/sample-scenarios";
import { expectNoAxeViolations, renderApp } from "../../test/render";

const ALERTS = `/tenders/${ids.tender}/alerts`;

describe("Alerts and delivery screen", () => {
  it("c_12_shows_reminder_schedule_quiet_hours_deferral_and_privacy_safe_delivery_log", async () => {
    const user = userEvent.setup();
    await renderApp({ path: ALERTS });
    expect(await screen.findByRole("heading", { level: 1, name: "Alerts and delivery" })).toBeTruthy();
    expect(screen.getByText(/Quiet hours: 21:00–07:00/)).toBeTruthy();

    const schedule = screen.getByRole("region", { name: "Deadline and milestone reminder schedule" });
    expect(schedule.textContent).toContain("D-14 submission deadline reminder");
    expect(schedule.textContent).toContain("Quiet-hours deferred to");

    await user.selectOptions(screen.getByLabelText("Channel"), "sms");
    expect(schedule.textContent).toContain("D-14 critical SMS reminder");
    expect(schedule.textContent).not.toContain("D-7 submission deadline reminder");

    const log = screen.getByRole("region", { name: "Privacy-safe delivery audit log (C-12)" });
    expect(log.textContent).toContain("SMTP_TIMEOUT");
    expect(log.textContent).toContain("Escalated to Authority Desk");
    // C-12: never exposes email addresses or phone numbers in logs.
    expect(log.textContent).not.toMatch(/@|\+\d{6,}/);
  });

  it("surfaces N-19 clock skew and N-17 sync alerts in final_24h_critical scenario", async () => {
    const { world, now } = buildScenarioWorld("final_24h_critical", "authority");
    await renderApp({ world, now, path: ALERTS });
    const integrity = await screen.findByRole("region", { name: "Sync and clock integrity (N-17, N-19)" });
    expect(integrity.textContent).toContain("Skew alert (+14 min exceeds threshold)");
    expect(integrity.textContent).toContain("Contested or failed pull");
    expect(screen.getByText("Final 24 hours")).toBeTruthy();
  });

  it("passes axe and asks for no missing translation in English and French", async () => {
    for (const language of ["en", "fr"] as const) {
      const { missingKeys, unmount } = await renderApp({ path: ALERTS, language });
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      unmount();
    }
  });
});
