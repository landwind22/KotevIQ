// Every date, time and number the interface shows goes through here. Each formatter takes
// an explicit IANA zone, so nothing ever renders in the browser's default zone.
import { PlainDate, TzName, type UtcMillis } from "../../bindings/schema";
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

/** Formats hundredths (e.g. 543 -> "5.43" in en, "5,43" in fr). */
export function formatHundredths(hundredths: number, lng: Language): string {
  return new Intl.NumberFormat(INTL_LOCALE[lng], {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  }).format(hundredths / 100);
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

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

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
