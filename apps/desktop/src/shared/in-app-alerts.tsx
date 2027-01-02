import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import type { AlertDetail, InAppAlert } from "../bindings/schema";
import { useAlertName } from "./alert-name";
import { useSession } from "./core";
import { formatCount, formatInstant, formatPlainDate, type Language, zoneCity } from "./i18n/format";

function describeAlert(detail: AlertDetail, t: TFunction, lng: Language): string {
  switch (detail.kind) {
    case "deadline_reminder":
      return t("alertDetail.deadline_reminder");
    case "deadline_confirmed":
      return t("alertDetail.deadline_confirmed", { title: detail.tender_title });
    case "deadline_updated":
      return t("alertDetail.deadline_updated", { title: detail.tender_title });
    case "milestone_reminder":
      return detail.milestone !== null
        ? t("alertDetail.milestone_reminder", { name: detail.milestone })
        : t("alertDetail.milestone_reminder_unnamed");
    case "section_published":
      return t("alertDetail.section_published", { department: t(`department.${detail.department}`) });
    case "readiness_changed":
      return t(detail.blocked ? "alertDetail.readiness_changed_blocked" : "alertDetail.readiness_changed", {
        from: t(`band.${detail.from}`),
        to: t(`band.${detail.to}`),
      });
    case "mandatory_gate_open":
      return t("alertDetail.mandatory_gate_open");
    case "addendum_updated":
      return t("alertDetail.addendum_updated", {
        added: formatCount(detail.added, lng),
        changed: formatCount(detail.changed, lng),
        removed: formatCount(detail.removed, lng),
      });
    case "missing_item_due": {
      const due = `${formatInstant(detail.due_at, detail.due_tz, lng)} (${zoneCity(detail.due_tz, lng)})`;
      return t("alertDetail.missing_item_due", { due, brief: detail.brief });
    }
    case "release_approved":
      if (detail.release !== null) {
        return t("alertDetail.release_approved_round", {
          title: detail.tender_title,
          round: formatCount(detail.release.round, lng),
          insertions: t("alertDetail.release_insertions", {
            count: detail.release.insertions,
            n: formatCount(detail.release.insertions, lng),
          }),
        });
      }
      return t("alertDetail.release_approved", { title: detail.tender_title });
    case "review_release":
      return t("alertDetail.review_release", { title: detail.tender_title });
    case "with_authority":
      return t("alertDetail.with_authority");
    case "key_rotated_here":
      return t("alertDetail.key_rotated_here");
    case "tender_key_epoch":
      return t("alertDetail.tender_key_epoch", { epoch: formatCount(detail.epoch, lng) });
    case "person_removed":
      return t("alertDetail.person_removed");
    case "key_handed_over":
      return t("alertDetail.key_handed_over");
    case "licence_expiring":
      return t("alertDetail.licence_expiring", {
        count: detail.days_left,
        n: formatCount(detail.days_left, lng),
      });
    case "licence_expired":
      return t("alertDetail.licence_expired");
    case "indexing_finished":
      return t("alertDetail.indexing_finished", {
        indexed: t("alertDetail.files_indexed", {
          count: detail.files_indexed,
          n: formatCount(detail.files_indexed, lng),
        }),
        locked: t("alertDetail.files_locked", {
          count: detail.files_locked,
          n: formatCount(detail.files_locked, lng),
        }),
      });
    case "retention_ending":
      return t(detail.auto_delete ? "alertDetail.retention_ending_auto" : "alertDetail.retention_ending_manual", {
        title: detail.tender_title,
        date: formatPlainDate(detail.ends_on, lng),
      });
    case "evidence_expiring":
      return detail.clause_ref !== null
        ? t("alertDetail.evidence_expiring", {
            clause: detail.clause_ref,
            date: formatPlainDate(detail.expires_on, lng),
          })
        : t("alertDetail.evidence_expiring_unnamed", {
            date: formatPlainDate(detail.expires_on, lng),
          });
    case "legacy":
      return detail.summary;
  }
}

export function InAppAlerts({ alerts, lng }: { alerts: readonly InAppAlert[]; lng: Language }) {
  const { t } = useTranslation();
  const nameOf = useAlertName();
  const userZone = useSession().time_zone;
  return (
    <ul className="text-sm">
      {alerts.map((alert) => (
        <li
          key={`${alert.code}-${alert.created_at}-${alert.detail.kind}-${JSON.stringify(alert.detail)}`}
          className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-0.5 border-rule border-b py-2.5 last:border-b-0"
        >
          <div>
            <p className="font-medium">{nameOf(alert.code)}</p>
            <p lang={alert.detail.kind === "legacy" ? "en" : undefined} className="text-ink-2">
              {describeAlert(alert.detail, t, lng)}
            </p>
          </div>
          <span className="text-ink-2 text-xs">{formatInstant(alert.created_at, userZone, lng)}</span>
        </li>
      ))}
    </ul>
  );
}
