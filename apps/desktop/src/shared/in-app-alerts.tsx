import type { InAppAlert } from "../bindings/schema";
import { useAlertName } from "./alert-name";
import { useSession } from "./core";
import { formatInstant, type Language } from "./i18n/format";

/** Alerts by name and time. The core writes the detail in English, so it is marked as English. */
export function InAppAlerts({ alerts, lng }: { alerts: readonly InAppAlert[]; lng: Language }) {
  const nameOf = useAlertName();
  const userZone = useSession().time_zone;
  return (
    <ul className="text-sm">
      {alerts.map((alert) => (
        <li
          key={`${alert.code}-${alert.created_at}-${alert.summary}`}
          className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-0.5 border-rule border-b py-2.5 last:border-b-0"
        >
          <div>
            <p className="font-medium">{nameOf(alert.code)}</p>
            <p lang="en" className="text-ink-2">
              {alert.summary}
            </p>
          </div>
          <span className="text-ink-2 text-xs">{formatInstant(alert.created_at, userZone, lng)}</span>
        </li>
      ))}
    </ul>
  );
}
