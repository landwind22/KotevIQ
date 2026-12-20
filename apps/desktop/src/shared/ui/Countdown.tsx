import { useTranslation } from "react-i18next";
import type { Deadline, TzName } from "../../bindings/schema";
import { useNow } from "../core";
import {
  asLanguage,
  countdown,
  countdownParts,
  formatClock,
  formatInstant,
  sameCalendarDay,
  zoneCity,
} from "../i18n/format";
import { AlertIcon } from "./icons";

/**
 * The one-line countdown (FR-89): time left, then the deadline in the tender's zone and in the
 * user's. The user's side repeats the date only when it falls on another day there.
 */
export function Countdown({ deadline, userZone }: { deadline: Deadline | null; userZone: TzName }) {
  const { t, i18n } = useTranslation();
  const now = useNow();
  const lng = asLanguage(i18n.language);
  if (deadline === null) {
    return (
      <p className="inline-flex items-center gap-2 font-semibold text-lg text-mid leading-[1.33]">
        <AlertIcon />
        <span>{t("countdown.unconfirmed")}</span>
      </p>
    );
  }
  const left = countdown(deadline.at, now);
  const [a, b] = countdownParts(left, lng);
  const passed = left.kind === "passed" || left.kind === "passed_days";
  const final = left.kind === "hours";
  return (
    <p className="flex flex-wrap items-baseline gap-x-5 gap-y-1">
      {final && (
        <span className="inline-flex items-center gap-1 self-center rounded-sm border-2 border-nogo bg-nogo-wash px-2 py-0.5 font-semibold text-nogo text-sm tracking-wide">
          <AlertIcon />
          {t("countdown.final")}
        </span>
      )}
      <span
        className={`font-display font-semibold text-3xl leading-[1.15] tracking-tight ${
          passed || final ? "text-nogo" : "text-ink"
        }`}
      >
        {t(passed ? "countdown.passed" : "countdown.left", { a, b })}
      </span>
      <span className="text-base">
        {t("countdown.tender", {
          time: formatInstant(deadline.at, deadline.tz, lng),
          city: zoneCity(deadline.tz, lng),
        })}
      </span>
      <span className="text-base text-ink-2">
        {t("countdown.yours", {
          time: sameCalendarDay(deadline.at, deadline.tz, userZone)
            ? formatClock(deadline.at, userZone, lng, true)
            : formatInstant(deadline.at, userZone, lng),
          city: zoneCity(userZone, lng),
        })}
      </span>
    </p>
  );
}
