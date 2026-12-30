// Every date, time and number the interface shows goes through here. Each formatter takes
// an explicit IANA zone, so nothing ever renders in the browser's default zone.
import { PlainDate, TzName, UtcMillis } from "../../bindings/schema";
import frenchZoneCities from "./zone-cities.fr.json";

export type Language = "en" | "fr";
const INTL_LOCALE: Record<Language, string> = { en: "en-GB", fr: "fr-FR" };

export const asLanguage = (lng: string): Language => (lng.startsWith("fr") ? "fr" : "en");

/** "Wed 10 Mar 2027, 16:00 WAT" in the given zone. */
export function formatInstant(at: UtcMillis, zone: TzName, lng: Language): string {
  return new Intl.DateTimeFormat(INTL_LOCALE[lng], {
    timeZone: zone,
    weekday: "short",
    day: "numeric",
    month: "short",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    timeZoneName: "short",
  }).format(at);
}

/** "08:52", or "08:52 GMT+1" with the zone's name, in the given zone. */
export function formatClock(at: UtcMillis, zone: TzName, lng: Language, withZoneName = false): string {
  return new Intl.DateTimeFormat(INTL_LOCALE[lng], {
    timeZone: zone,
    hour: "2-digit",
    minute: "2-digit",
    ...(withZoneName ? { timeZoneName: "short" } : {}),
  }).format(at);
}

/** "26 Feb, 08:52" in the given zone: a time on a day that is not today. */
export function formatDayClock(at: UtcMillis | number, zone: TzName, lng: Language): string {
  return new Intl.DateTimeFormat(INTL_LOCALE[lng], {
    timeZone: zone,
    day: "numeric",
    month: "short",
    hour: "2-digit",
    minute: "2-digit",
  }).format(at);
}

/** "HSE, Finance and QA/QC", in the language's own way of listing. */
export const formatNames = (names: string[], lng: Language): string =>
  new Intl.ListFormat(INTL_LOCALE[lng], { type: "conjunction" }).format(names);

/** "1.8 MB", or "12 kB" below a megabyte. */
export function formatFileSize(bytes: number, lng: Language): string {
  const [value, unit] = bytes < 1_000_000 ? [Math.ceil(bytes / 1000), "kilobyte"] : [bytes / 1_000_000, "megabyte"];
  return new Intl.NumberFormat(INTL_LOCALE[lng], { style: "unit", unit, maximumFractionDigits: 1 }).format(value);
}

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** The clock on the wall in a zone, as a `datetime-local` input holds it: "2027-03-10T16:00". */
export function wallTime(at: UtcMillis | number, zone: TzName): string {
  // The Swedish form is the ISO one, with a space where the input wants a T.
  return new Intl.DateTimeFormat("sv-SE", { timeZone: zone, dateStyle: "short", timeStyle: "short" })
    .format(at)
    .replace(" ", "T");
}

/** What a typed wall time names in a zone. `twice` holds the earlier instant, which is the safe one for a deadline. */
export type TypedTime = { kind: "once" | "twice"; at: UtcMillis } | { kind: "skipped" } | { kind: "unreadable" };

/** Reads a `datetime-local` value as the wall time of a zone, across its clock changes. */
export function readWallTime(local: string, zone: TzName): TypedTime {
  // A browser reports a half-typed year as 0002, and Date.parse guesses at a half-typed date.
  const asUtc = /^(19|20|21)\d\d-\d\d-\d\dT\d\d:\d\d$/.test(local) ? Date.parse(`${local}:00Z`) : Number.NaN;
  if (Number.isNaN(asUtc)) return { kind: "unreadable" };
  // A zone's offset a day either side covers both sides of any clock change near the typed time.
  const offsets = new Set([-DAY, DAY].map((d) => Date.parse(`${wallTime(asUtc + d, zone)}:00Z`) - (asUtc + d)));
  const [first, second] = [...offsets]
    .map((offset) => asUtc - offset)
    .filter((at) => wallTime(at, zone) === local)
    .sort((a, b) => a - b);
  if (first === undefined) return { kind: "skipped" };
  return { kind: second === undefined ? "once" : "twice", at: UtcMillis.parse(first) };
}

/** The calendar date an instant falls on in a zone, as the core counts days (`date_in`). */
export function dateIn(at: UtcMillis | number, zone: TzName): PlainDate {
  return PlainDate.parse(new Intl.DateTimeFormat("en-CA", { timeZone: zone, dateStyle: "short" }).format(at));
}

export function formatRecent(at: UtcMillis, now: number, zone: TzName, lng: Language): string {
  return dateIn(at, zone) === dateIn(now, zone) ? formatClock(at, zone, lng) : formatDayClock(at, zone, lng);
}

export function formatDaysAgo(at: UtcMillis, now: number, lng: Language): string {
  return new Intl.RelativeTimeFormat(INTL_LOCALE[lng]).format(-Math.floor((now - at) / DAY), "day");
}

const UTC = TzName.parse("UTC");

/** The day the core counts in (`TenderState::today`): the tender's zone, or UTC before the deadline is confirmed. */
export function tenderToday(now: number, zone: TzName | undefined): PlainDate {
  return dateIn(now, zone ?? UTC);
}

/** True when the instant falls on the same calendar date in both zones. */
export function sameCalendarDay(at: UtcMillis, a: TzName, b: TzName): boolean {
  const day = (zone: TzName) => new Intl.DateTimeFormat("en-CA", { timeZone: zone, dateStyle: "short" }).format(at);
  return day(a) === day(b);
}

/** A calendar date from a document. It has no zone, so it is laid out at UTC midnight and read back at UTC. */
/** The last day a licence holds. It ends with that day in UTC, so the instant itself is already the next one. */
export function formatLastDay(endsAt: UtcMillis, lng: Language): string {
  return new Intl.DateTimeFormat(INTL_LOCALE[lng], {
    timeZone: "UTC",
    day: "numeric",
    month: "long",
    year: "numeric",
  }).format(endsAt - 1);
}

export function formatPlainDate(date: PlainDate, lng: Language): string {
  return new Intl.DateTimeFormat(INTL_LOCALE[lng], {
    timeZone: "UTC",
    day: "numeric",
    month: "short",
    year: "numeric",
  }).format(Date.parse(`${date}T00:00:00Z`));
}

const FRENCH_CITIES: Readonly<Record<string, string>> = frenchZoneCities.cities;

/**
 * shortcut: CLDR keys a few renamed zones by their old IANA names (Asia/Calcutta, Europe/Kiev), so
 * the new names read in English in French; add CLDR's zone aliases if a user reports one.
 */
export const zoneCity = (zone: TzName, lng: Language): string =>
  (lng === "fr" ? FRENCH_CITIES[zone] : undefined) ?? (zone.split("/").pop() ?? zone).replaceAll("_", " ");

/** Whole percent, rounded down from the core's basis points: 9899 shows 98%, never 99%. */
export function formatPercent(basisPoints: number, lng: Language): string {
  return new Intl.NumberFormat(INTL_LOCALE[lng], { style: "unit", unit: "percent" }).format(
    Math.floor(basisPoints / 100),
  );
}

/** A requirement weight, held in thousandths: 2500 shows 2.5. */
export function formatWeight(thousandths: number, lng: Language): string {
  return new Intl.NumberFormat(INTL_LOCALE[lng], { maximumFractionDigits: 3 }).format(thousandths / 1000);
}

export function formatCount(n: number, lng: Language): string {
  return new Intl.NumberFormat(INTL_LOCALE[lng]).format(n);
}

/** A number at a fixed number of decimals: 0.812 shows "0.812" in en and "0,812" in fr. */
export function formatFixed(value: number, digits: number, lng: Language): string {
  return new Intl.NumberFormat(INTL_LOCALE[lng], {
    minimumFractionDigits: digits,
    maximumFractionDigits: digits,
  }).format(value);
}

/** Formats hundredths (e.g. 543 -> "5.43" in en, "5,43" in fr). */
export function formatHundredths(hundredths: number, lng: Language): string {
  return formatFixed(hundredths / 100, 2, lng);
}

/** A ratio in basis points at one decimal: 3000 shows "30.0%" in en and "30,0 %" in fr. */
export function formatRatio(basisPoints: number, lng: Language): string {
  return new Intl.NumberFormat(INTL_LOCALE[lng], {
    style: "percent",
    minimumFractionDigits: 1,
    maximumFractionDigits: 1,
  }).format(basisPoints / 10_000);
}

/** The distance between two percentages in points, never rounded: 410 basis points show "4.1" in en and "4,1" in fr. */
export function formatPoints(basisPoints: number, lng: Language): string {
  return new Intl.NumberFormat(INTL_LOCALE[lng], { maximumFractionDigits: 2 }).format(basisPoints / 100);
}

/** Signed basis-point delta formatted as a localised percent (e.g. "+1.20%" / "+1,20 %"). */
export function formatSignedDeltaBp(deltaBp: number, lng: Language): string {
  return new Intl.NumberFormat(INTL_LOCALE[lng], {
    style: "percent",
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
    signDisplay: "exceptZero",
  }).format(deltaBp / 10_000);
}

/** Short date in the given zone ("26 Feb" / "26 févr."). */
export function formatShortDay(at: UtcMillis, zone: TzName, lng: Language): string {
  return new Intl.DateTimeFormat(INTL_LOCALE[lng], {
    timeZone: zone,
    day: "numeric",
    month: "short",
  }).format(at);
}

export type Countdown =
  | { kind: "days"; days: number; hours: number }
  | { kind: "hours"; hours: number; minutes: number }
  | { kind: "passed"; hours: number; minutes: number }
  | { kind: "passed_days"; days: number; hours: number };

const daysAndHours = (span: number) => ({ days: Math.floor(span / DAY), hours: Math.floor((span % DAY) / HOUR) });
const hoursAndMinutes = (span: number) => ({
  hours: Math.floor(span / HOUR),
  minutes: Math.floor((span % HOUR) / MINUTE),
});

export function countdown(deadline: UtcMillis, now: number): Countdown {
  const left = deadline - now;
  if (left <= 0) {
    const over = now - deadline;
    return over < DAY ? { kind: "passed", ...hoursAndMinutes(over) } : { kind: "passed_days", ...daysAndHours(over) };
  }
  return left < DAY ? { kind: "hours", ...hoursAndMinutes(left) } : { kind: "days", ...daysAndHours(left) };
}

function unit(n: number, u: "day" | "hour" | "minute", lng: Language): string {
  return new Intl.NumberFormat(INTL_LOCALE[lng], {
    style: "unit",
    unit: u,
    unitDisplay: u === "day" ? "long" : "short",
  }).format(n);
}

/** The two amounts of a countdown, already localised: ["12 days", "6 hr"]. */
export function countdownParts(c: Countdown, lng: Language): [string, string] {
  return "days" in c
    ? [unit(c.days, "day", lng), unit(c.hours, "hour", lng)]
    : [unit(c.hours, "hour", lng), unit(c.minutes, "minute", lng)];
}
