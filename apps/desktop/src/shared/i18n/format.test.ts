import { describe, expect, it } from "vitest";
import { PlainDate, TzName, UtcMillis } from "../../bindings/schema";
import { countdown, formatInstant, formatPercent, formatPlainDate } from "./format";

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
});
