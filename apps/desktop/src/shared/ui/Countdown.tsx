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

/**
 * The one-line countdown (FR-89): time left, then the deadline in the tender's zone and in the
 * user's. The user's side repeats the date only when it falls on another day there.
 */
export function Countdown({ deadline, userZone }: { deadline: Deadline | null; userZone: TzName }) {
  const { t, i18n } = useTranslation();
  const now = useNow();
  const lng = asLanguage(i18n.language);
  if (deadline === null) {
    return <p className="font-semibold text-lg text-mid">{t("countdown.unconfirmed")}</p>;
  }
  const left = countdown(deadline.at, now);
  const [a, b] = countdownParts(left, lng);
  const passed = left.kind === "passed" || left.kind === "passed_days";
  const final = left.kind === "hours";
  return (
    <p className="flex flex-wrap items-baseline gap-x-5 gap-y-1">
      {final && (
        <span className="self-center rounded-sm border-2 border-nogo bg-nogo-wash px-2 py-0.5 font-semibold text-nogo text-sm tracking-wide">
          {t("countdown.final")}
        </span>
      )}
      <span className={`font-semibold text-3xl tracking-tight ${passed || final ? "text-nogo" : "text-ink"}`}>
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
