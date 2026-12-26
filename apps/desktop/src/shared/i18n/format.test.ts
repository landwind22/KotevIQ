import { describe, expect, it } from "vitest";
import { PlainDate, TzName, UtcMillis } from "../../bindings/schema";
import {
  countdown,
  countdownParts,
  dateIn,
  formatDayClock,
  formatFixed,
  formatInstant,
  formatPercent,
  formatPlainDate,
  formatRatio,
  readWallTime,
  wallTime,
  zoneCity,
} from "./format";

const at = (iso: string) => UtcMillis.parse(Date.parse(iso));
const lagos = TzName.parse("Africa/Lagos");
const HOUR = 3_600_000;

describe("formatting", () => {
  it("runs every test in a zone no user has, so a default-zone slip shows", () => {
    expect(new Intl.DateTimeFormat().resolvedOptions().timeZone).toBe("Pacific/Kiritimati");
  });

  it("renders an instant in the zone it is given, never the default one", () => {
    const text = formatInstant(at("2027-03-10T15:00:00Z"), lagos, "en");
    expect(text).toContain("16:00");
    expect(text).toContain("10 Mar 2027");
    expect(text).not.toContain("05:00");
  });

  it("keeps a document date on its own calendar day in every zone", () => {
    expect(formatPlainDate(PlainDate.parse("2027-03-03"), "en")).toBe("3 Mar 2027");
  });

  it("fr_40_rounds_basis_points_down_to_a_whole_percent", () => {
    expect(formatPercent(9_899, "en")).toBe("98%");
    expect(formatPercent(9_900, "en")).toBe("99%");
    expect(formatPercent(10_000, "en")).toBe("100%");
    expect(formatPercent(59, "en")).toBe("0%");
    expect(formatPercent(9_899, "fr")).toMatch(/^98\s%$/);
  });

  it("fr_89_counts_hours_and_minutes_in_the_final_day", () => {
    const deadline = at("2027-03-10T15:00:00Z");
    expect(countdown(deadline, deadline - 24 * HOUR)).toEqual({ kind: "days", days: 1, hours: 0 });
    expect(countdown(deadline, deadline - 24 * HOUR + 60_000)).toEqual({ kind: "hours", hours: 23, minutes: 59 });
    expect(countdown(deadline, deadline)).toEqual({ kind: "passed", hours: 0, minutes: 0 });
    expect(countdown(deadline, deadline + 90 * 60_000)).toEqual({ kind: "passed", hours: 1, minutes: 30 });
  });

  it("fr_89_counts_a_deadline_passed_a_day_or_more_ago_in_days_and_hours", () => {
    const deadline = at("2027-03-10T15:00:00Z");
    expect(countdown(deadline, deadline + 24 * HOUR - 60_000)).toEqual({ kind: "passed", hours: 23, minutes: 59 });
    expect(countdown(deadline, deadline + 24 * HOUR)).toEqual({ kind: "passed_days", days: 1, hours: 0 });
    const late = countdown(deadline, deadline + 51 * HOUR + 59 * 60_000);
    expect(late).toEqual({ kind: "passed_days", days: 2, hours: 3 });
    expect(countdownParts(late, "en")).toEqual(["2 days", "3 hrs"]);
    // French keeps each amount on one line with no-break spaces.
    expect(countdownParts(late, "fr").map((part) => part.replace(/\s/gu, " "))).toEqual(["2 jours", "3 h"]);
  });
});

describe("days", () => {
  it("reads the calendar date in the zone given, as the core does", () => {
    // 23:30 UTC on 28 Feb is already 1 March in Lagos (UTC+1) and in Kiritimati, the test default.
    const late = at("2027-02-28T23:30:00Z");
    expect(dateIn(late, lagos)).toBe("2027-03-01");
    expect(dateIn(late, TzName.parse("Europe/London"))).toBe("2027-02-28");
  });

  it("names a zone's city in the reader's language, as CLDR spells it", () => {
    const london = TzName.parse("Europe/London");
    expect(zoneCity(london, "en")).toBe("London");
    expect(zoneCity(london, "fr")).toBe("Londres");
    expect(zoneCity(lagos, "fr")).toBe("Lagos");
    expect(zoneCity(TzName.parse("America/Argentina/Rio_Gallegos"), "en")).toBe("Rio Gallegos");
    expect(zoneCity(TzName.parse("America/Argentina/Rio_Gallegos"), "fr")).toBe("Río Gallegos");
  });

  it("names the day with the time when it is not today", () => {
    expect(formatDayClock(at("2027-02-26T08:52:00Z"), TzName.parse("Europe/London"), "en")).toBe("26 Feb, 08:52");
  });
});

describe("a typed wall time", () => {
  const zone = (name: string) => TzName.parse(name);

  it("means the clock of the zone it is typed for, never UTC", () => {
    expect(readWallTime("2027-03-10T16:00", zone("Africa/Lagos"))).toEqual({
      kind: "once",
      at: at("2027-03-10T15:00:00Z"),
    });
    expect(readWallTime("2027-07-01T09:30", zone("Asia/Kolkata"))).toEqual({
      kind: "once",
      at: at("2027-07-01T04:00:00Z"),
    });
  });

  it("follows the zone's offset on the day, either side of a clock change", () => {
    const london = zone("Europe/London");
    expect(readWallTime("2027-03-28T00:30", london)).toMatchObject({ at: at("2027-03-28T00:30:00Z") });
    expect(readWallTime("2027-03-28T02:30", london)).toMatchObject({ at: at("2027-03-28T01:30:00Z") });
  });

  it("refuses a time the clocks skip, and takes the earlier of a time they repeat", () => {
    expect(readWallTime("2027-03-28T01:30", zone("Europe/London"))).toEqual({ kind: "skipped" });
    expect(readWallTime("2027-10-31T01:30", zone("Europe/London"))).toEqual({
      kind: "twice",
      at: at("2027-10-31T00:30:00Z"),
    });
    expect(readWallTime("2011-12-30T12:00", zone("Pacific/Apia"))).toEqual({ kind: "skipped" });
  });

  it("reads back what it wrote, and refuses an empty or half-typed value", () => {
    for (const year of ["0002", "0020", "0202", "9999"])
      expect(readWallTime(`${year}-12-31T16:00`, TzName.parse("Africa/Lagos"))).toEqual({ kind: "unreadable" });
    for (const name of ["Africa/Lagos", "America/St_Johns", "Pacific/Kiritimati", "UTC"]) {
      const instant = UtcMillis.parse(at("2027-03-10T15:07:00Z"));
      expect(readWallTime(wallTime(instant, zone(name)), zone(name))).toEqual({ kind: "once", at: instant });
    }
    expect(readWallTime("", zone("UTC"))).toEqual({ kind: "unreadable" });
    expect(readWallTime("2027-03-", zone("UTC"))).toEqual({ kind: "unreadable" });
  });
});

describe("decimals", () => {
  it("uses the reader's decimal mark", () => {
    expect(formatFixed(0.812, 3, "en")).toBe("0.812");
    expect(formatFixed(0.812, 3, "fr")).toBe("0,812");
    expect(formatRatio(3000, "en")).toBe("30.0%");
    expect(formatRatio(3000, "fr")).toMatch(/^30,0\s%$/);
  });
});
