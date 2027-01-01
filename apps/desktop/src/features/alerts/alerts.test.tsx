import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { createApi } from "../../bindings/api";
import { ids, leadWorld, memoryCore, sampleWorld } from "../../bindings/memory";
import { buildScenarioWorld } from "../../bindings/sample-scenarios";
import { expectNoAxeViolations, renderApp } from "../../test/render";

const ALERTS = `/tenders/${ids.tender}/alerts`;

describe("Alerts and delivery screen", () => {
  it("c_12_shows_reminder_schedule_quiet_hours_deferral_and_privacy_safe_delivery_log", async () => {
    const user = userEvent.setup();
    await renderApp({ path: ALERTS });
    expect(await screen.findByRole("heading", { level: 1, name: "Alerts and reminders" })).toBeTruthy();
    expect(screen.getByText(/Quiet hours are 21:00 to 07:00/)).toBeTruthy();

    const schedule = screen.getByRole("region", { name: "Planned reminders" });
    expect(schedule.textContent).toContain("Submission deadline reminder");
    expect(schedule.textContent).toContain("HSE ISO 45001 renewal milestone (D-1)");
    expect(schedule.textContent).toMatch(/Waits until .* \(quiet hours\)/);

    await user.selectOptions(screen.getByLabelText("Channel"), "sms");
    expect(schedule.textContent).toContain("HSE ISO 45001 renewal milestone (D-1)");
    expect(schedule.textContent).not.toContain("in_app");

    const log = screen.getByRole("region", { name: "What was sent" });
    expect(log.textContent).toContain("SMTP_TIMEOUT");
    expect(log.textContent).toContain("Escalated to Authority Desk");
    // C-12: never exposes email addresses or phone numbers in logs.
    expect(log.textContent).not.toMatch(/@|\+\d{6,}/);
  });

  it("surfaces N-19 clock skew and N-17 sync alerts in final_24h_critical scenario", async () => {
    const { world, now } = buildScenarioWorld("final_24h_critical", "authority");
    await renderApp({ world, now, path: ALERTS });
    const integrity = await screen.findByRole("region", { name: "Sync and clock" });
    expect(integrity.textContent).toContain("Wrong by +14 min.");
    expect(integrity.textContent).toContain(
      "KotevIQ could not reach everything in the place where Work Packs are kept",
    );
    expect(screen.getByText("Final 24 hours")).toBeTruthy();
  });

  it("fr_32_the_authority_switches_sms_on_from_alerts", async () => {
    const user = userEvent.setup();
    await renderApp({ path: ALERTS });
    const toggle = await screen.findByLabelText("Send SMS reminders in the last 72 hours");
    expect(toggle).toHaveProperty("checked", false);
    await user.click(toggle);
    expect(await screen.findByText("SMS reminders are on.")).toBeTruthy();
    expect(toggle).toHaveProperty("checked", true);
    await user.click(toggle);
    expect(await screen.findByText("SMS reminders are off.")).toBeTruthy();
    expect(toggle).toHaveProperty("checked", false);
    const leadApi = createApi(memoryCore(leadWorld()).transport);
    await expect(leadApi.smsEnabled()).rejects.toThrow(/not_allowed/);
    await expect(leadApi.setSmsEnabled({ enabled: true })).rejects.toThrow(/not_allowed/);
  });

  it("standby_the_authority_names_a_second_pc_from_alerts", async () => {
    const user = userEvent.setup();
    await renderApp({ path: ALERTS });
    const select = await screen.findByLabelText("Second PC that may send an external reminder");
    expect(select).toHaveProperty("value", "");
    expect(within(select).getByRole("option", { name: /^Tunde Bakare/ })).toBeTruthy();
    await user.selectOptions(select, "01900000-0000-7000-8000-00000000005c");
    await user.click(screen.getByRole("button", { name: "Save the standby PC" }));
    expect(await screen.findByText("The standby PC is saved.")).toBeTruthy();
    expect(select).toHaveProperty("value", "01900000-0000-7000-8000-00000000005c");
    const leadApi = createApi(memoryCore(leadWorld()).transport);
    await expect(leadApi.setStandbyPc({ deviceId: "01900000-0000-7000-8000-00000000005c" })).rejects.toThrow(
      /not_allowed/,
    );
  });

  it("n_01_saves_reminder_routes_without_showing_the_password", async () => {
    const user = userEvent.setup();
    await renderApp({ path: ALERTS });
    await screen.findByRole("heading", { name: "Reminder routes on this Authority PC" });
    await user.type(screen.getByLabelText("Mail server host"), "smtp.example.org");
    await user.type(screen.getByLabelText("Mail server port"), "587");
    await user.type(screen.getByLabelText("Mail server password"), "secret-pass");
    await user.click(screen.getByRole("button", { name: "Save reminder routes" }));
    expect(await screen.findByText("Reminder routes saved on this PC.")).toBeTruthy();
    expect(screen.getByText("A mail server password is stored.")).toBeTruthy();
    expect(screen.queryByDisplayValue("secret-pass")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Send a test email" }));
    expect(await screen.findByText("The test message was sent.")).toBeTruthy();
    await user.type(screen.getByLabelText("Mail server user"), "alerts");
    await user.type(screen.getByLabelText("Mail from address"), "alerts@example.org");
    await user.type(screen.getByLabelText("Push server URL"), "https://ntfy.example.org");
    await user.type(screen.getByLabelText("Push server token"), "token");
    await user.type(screen.getByLabelText("SMS gateway URL"), "http://192.168.1.20:8080");
    await user.type(screen.getByLabelText("SMS gateway user"), "sms");
    await user.type(screen.getByLabelText("SMS gateway password"), "sms-pass");
    await user.type(screen.getByLabelText("USB modem port"), "/dev/ttyUSB0");
    await user.click(screen.getByRole("button", { name: "Save reminder routes" }));
    expect(await screen.findByText("Reminder routes saved on this PC.")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Send a test push" }));
    expect(await screen.findByText("The test message was sent.")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Send a test SMS" }));
    expect(await screen.findByText("The test message was sent.")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Run SMS health check" }));
    expect(await screen.findByText("SMS health check completed.")).toBeTruthy();
    expect(screen.getByText("Android gateway health: OK")).toBeTruthy();
    expect(screen.getByText("USB modem health: OK (signal 18 of 31)")).toBeTruthy();
  });

  it("route_b_a_test_sms_succeeds_when_only_the_modem_port_is_saved", async () => {
    const user = userEvent.setup();
    await renderApp({ path: ALERTS });
    await screen.findByRole("heading", { name: "Reminder routes on this Authority PC" });
    await user.type(screen.getByLabelText("USB modem port"), "/dev/ttyUSB0");
    await user.click(screen.getByRole("button", { name: "Save reminder routes" }));
    expect(await screen.findByText("Reminder routes saved on this PC.")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Send a test SMS" }));
    expect(await screen.findByText("The test message was sent.")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Run SMS health check" }));
    expect(await screen.findByText("SMS health check completed.")).toBeTruthy();
    expect(screen.getByText("Android gateway health: Not configured")).toBeTruthy();
    expect(screen.getByText("USB modem health: OK (signal 18 of 31)")).toBeTruthy();
    const leadApi = createApi(memoryCore(leadWorld()).transport);
    await expect(leadApi.checkSmsHealth()).rejects.toThrow(/not_allowed/);
  });

  it("sms_order_the_authority_sets_modem_before_android_gateway_in_alerts", async () => {
    const user = userEvent.setup();
    await renderApp({ path: ALERTS });
    const select = await screen.findByLabelText("SMS route order");
    expect(select).toHaveProperty("value", "abc");
    await user.selectOptions(select, "bac");
    await user.click(screen.getByRole("button", { name: "Save reminder routes" }));
    expect(await screen.findByText("Reminder routes saved on this PC.")).toBeTruthy();
    expect(select).toHaveProperty("value", "bac");
    const api = createApi(memoryCore(sampleWorld()).transport);
    await expect(
      api.saveNotificationRoutes({
        smtpHost: null,
        smtpPort: null,
        smtpUser: null,
        smtpPass: null,
        smtpFrom: null,
        ntfyUrl: null,
        ntfyToken: null,
        smsUrl: null,
        smsUser: null,
        smsPass: null,
        modemPort: null,
        smsOrder: ["sms_modem", "sms_modem", "sms_aggregator"],
      }),
    ).rejects.toThrow(/invalid/);
  });

  it("refuses a test send before a route is saved and refuses a lead route read", async () => {
    const user = userEvent.setup();
    await renderApp({ path: ALERTS });
    await screen.findByRole("heading", { name: "Reminder routes on this Authority PC" });
    await user.click(screen.getByRole("button", { name: "Send a test email" }));
    expect(await screen.findByText("The reminder route was refused.")).toBeTruthy();
    const leadApi = createApi(memoryCore(leadWorld()).transport);
    await expect(leadApi.notificationRoutes()).rejects.toThrow(/not_allowed/);
    await expect(leadApi.testNotificationRoute({ channel: "fax" })).rejects.toThrow(/not_allowed|invalid/);
    const api = createApi(memoryCore(sampleWorld()).transport);
    await expect(api.testNotificationRoute({ channel: "fax" })).rejects.toThrow(/invalid/);
  });

  it("n_01_saves_local_alert_addresses_on_this_pc", async () => {
    const user = userEvent.setup();
    await renderApp({ path: ALERTS });
    await screen.findByRole("heading", { level: 1, name: "Alerts and reminders" });
    await user.type(screen.getByLabelText("Email address"), "authority@example.test");
    await user.type(screen.getByLabelText("SMS number"), "+2348005550101");
    await user.click(screen.getByRole("button", { name: "Save alert addresses" }));
    expect(await screen.findByText("Alert addresses saved on this PC.")).toBeTruthy();
    expect(screen.getByLabelText("Email address")).toHaveProperty("value", "authority@example.test");
  });

  it("n_01_the_bid_manager_sees_the_reminders_and_where_the_log_is_and_saves_own_addresses", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.session = { ...world.session, key_id: ids.key.bidManager, person: "Ibrahim Sule", role: "bid_manager" };
    const [first] = world.alertsDelivery.schedule;
    if (!first) throw new Error("the sample plans no reminder");
    world.alertsDelivery.schedule.push({
      ...first,
      alert_id: ids.tender,
      subject: { kind: "milestone", name: "Old deadline" },
      status: "cancelled",
    });
    const { core } = await renderApp({ path: ALERTS, world });
    // This PC sends nothing, so it claims nothing about what went out.
    const planned = within(await screen.findByRole("region", { name: "Planned reminders" }));
    expect(planned.getByText(/This PC planned these with what it knows/)).toBeTruthy();
    expect(planned.queryByText("Old deadline")).toBeNull();
    expect(planned.getAllByRole("columnheader").map((cell) => cell.textContent)).not.toContain("Status");
    expect(planned.queryByLabelText("Status")).toBeNull();
    const sent = screen.getByRole("region", { name: "What was sent" });
    expect(sent.textContent).toContain("The PC of the Authority sends the reminders");
    expect(sent.textContent).not.toContain("Nothing was sent yet.");
    await user.type(screen.getByLabelText("Email address"), "manager@example.test");
    expect(screen.getByRole("checkbox", { name: "Send me the deadline reminders of this team" })).toHaveProperty(
      "checked",
      true,
    );
    await user.click(screen.getByRole("button", { name: "Save alert addresses" }));
    expect(await screen.findByText("Alert addresses saved on this PC.")).toBeTruthy();
    expect(core.calls.findLast((call) => call.command === "save_notification_settings")?.args).toMatchObject({
      email: "manager@example.test",
      bidManager: true,
    });
    expect(screen.queryByText("Reminder routes on this Authority PC")).toBeNull();
    expect(core.calls.some((call) => call.command === "notification_routes")).toBe(false);
    await expectNoAxeViolations();
  });

  it("n_01_the_authority_always_gets_the_reminders_and_has_no_box_to_tick", async () => {
    await renderApp({ path: ALERTS });
    expect(await screen.findByLabelText("Email address")).toBeTruthy();
    expect(screen.queryByRole("checkbox", { name: "Send me the deadline reminders of this team" })).toBeNull();
    expect(screen.queryByText(/This PC planned these/)).toBeNull();
  });

  it("n_01_says_so_when_the_alert_addresses_are_refused", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    await renderApp({ world, path: ALERTS });
    const zone = await screen.findByLabelText("Your time zone");
    await user.clear(zone);
    await user.type(zone, " ");
    await user.click(screen.getByRole("button", { name: "Save alert addresses" }));
    expect(await screen.findByText(/The alert addresses were not saved/)).toBeTruthy();
    expect(screen.queryByText(/Alert addresses saved/)).toBeNull();
  });

  it("passes axe and asks for no missing translation in English and French", async () => {
    for (const language of ["en", "fr"] as const) {
      const { container, missingKeys, unmount } = await renderApp({ path: ALERTS, language });
      if (language === "fr") {
        expect(container.querySelectorAll('main [lang="en"]')).toHaveLength(0);
        expect(screen.getAllByText("Rappel d’échéance de dépôt").length).toBeGreaterThan(0);
      }
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      unmount();
    }
  });
});
