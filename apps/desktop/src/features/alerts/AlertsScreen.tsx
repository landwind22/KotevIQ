import { useSuspenseQuery } from "@tanstack/react-query";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import type { AlertsDelivery, ScheduledAlert, TenderId } from "../../bindings/schema";
import { useApi, useSession } from "../../shared/core";
import { asLanguage, formatCount, formatInstant, type Language, zoneCity } from "../../shared/i18n/format";
import { Countdown } from "../../shared/ui/Countdown";
import { Chip, type ChipLook } from "../../shared/ui/chip";
import { Field, SelectInput } from "../../shared/ui/field";
import {
  AlertIcon,
  BlockedIcon,
  GoIcon,
  IntermediateIcon,
  LockIcon,
  NoGoIcon,
  UnscoredIcon,
} from "../../shared/ui/icons";
import { Panel } from "../../shared/ui/panel";
import { DataTable, ROW_TH_CLASS, TD_CLASS, TH_CLASS } from "../../shared/ui/table";

const ALERT_STATUS_LOOK: Record<ScheduledAlert["status"], ChipLook> = {
  scheduled: { icon: UnscoredIcon, className: "text-ink-2 border-rule-strong" },
  sent: { icon: IntermediateIcon, className: "text-mid bg-mid-wash border-mid" },
  delivered: { icon: GoIcon, className: "text-go bg-go-wash border-go" },
  failed: { icon: NoGoIcon, className: "text-nogo bg-nogo-wash border-nogo" },
  deferred_quiet: { icon: IntermediateIcon, className: "text-mid bg-mid-wash border-mid border-dashed" },
  cancelled: { icon: UnscoredIcon, className: "text-ink-2 border-rule-strong border-dashed" },
};

const OUTCOME_LOOK: Record<AlertsDelivery["deliveries"][number]["outcome"], ChipLook> = {
  sent: { icon: IntermediateIcon, className: "text-mid bg-mid-wash border-mid" },
  delivered: { icon: GoIcon, className: "text-go bg-go-wash border-go" },
  failed: { icon: NoGoIcon, className: "text-nogo bg-nogo-wash border-nogo" },
  escalated_desk: { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid border-2" },
};

function ClockDriftLabel({ si, lng }: { si: AlertsDelivery["sync_integrity"]; lng: Language }) {
  const { t } = useTranslation();
  const offset = si.clock_offset_minutes;
  if (si.n_19) {
    if (offset === null) return t("alerts.integrityClockSkewUnknown");
    const signed = `${offset >= 0 ? "+" : ""}${formatCount(offset, lng)}`;
    return t("alerts.integrityClockSkew", { signed });
  }
  return offset === null
    ? t("alerts.integrityClockOkUnknown")
    : t("alerts.integrityClockOk", { min: formatCount(offset, lng) });
}

function IntegrityPanel({ alerts, lng }: { alerts: AlertsDelivery; lng: Language }) {
  const { t } = useTranslation();
  const { sync_integrity: si } = alerts;
  return (
    <Panel title={t("alerts.integrityTitle")}>
      <dl className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
        <div
          className={`flex flex-col gap-1 border p-3 text-sm ${
            si.n_19 ? "border-2 border-nogo bg-nogo-wash" : "border-rule bg-paper"
          }`}
        >
          <dt className="font-medium text-ink-2 text-xs">{t("alerts.integrityClock")}</dt>
          <dd className={`flex items-center gap-1.5 font-semibold ${si.n_19 ? "text-nogo" : "text-go"}`}>
            {si.n_19 ? <BlockedIcon /> : <GoIcon />}
            <ClockDriftLabel si={si} lng={lng} />
          </dd>
        </div>
        <div
          className={`flex flex-col gap-1 border p-3 text-sm ${
            si.n_17 ? "border-2 border-nogo bg-nogo-wash" : "border-rule bg-paper"
          }`}
        >
          <dt className="font-medium text-ink-2 text-xs">{t("alerts.integrityN17")}</dt>
          <dd className={`flex items-center gap-1.5 font-semibold ${si.n_17 ? "text-nogo" : "text-go"}`}>
            {si.n_17 ? <AlertIcon /> : <GoIcon />}
            {si.n_17
              ? t("alerts.integrityN17Warn", { code: si.last_pass_failure ?? t("alerts.contestedFallback") })
              : t("alerts.integrityN17Ok")}
          </dd>
        </div>
        <div
          className={`flex flex-col gap-1 border p-3 text-sm ${
            si.succession_unchecked > 0 ? "border-2 border-mid bg-mid-wash" : "border-rule bg-paper"
          }`}
        >
          <dt className="font-medium text-ink-2 text-xs">{t("alerts.integritySuccession")}</dt>
          <dd className="flex items-center gap-1.5 font-semibold text-lg">
            {si.succession_unchecked > 0 ? <AlertIcon /> : <GoIcon />}
            {formatCount(si.succession_unchecked, lng)}
          </dd>
        </div>
        <div className="flex flex-col gap-1 border border-rule bg-paper p-3 text-sm">
          <dt className="font-medium text-ink-2 text-xs">{t("alerts.integrityStore")}</dt>
          <dd className="font-medium text-xs">{si.workpack_store_mode}</dd>
        </div>
      </dl>
    </Panel>
  );
}

/** Deadline reminder schedule, quiet-hours deferral, C-12 delivery log, and N-17/N-19 sync alerts. */
export function AlertsScreen({ tenderId }: { tenderId: TenderId }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const session = useSession();

  const [channelFilter, setChannelFilter] = useState<ScheduledAlert["channel"] | "all">("all");
  const [statusFilter, setStatusFilter] = useState<ScheduledAlert["status"] | "all">("all");

  const { data: alerts } = useSuspenseQuery({
    queryKey: ["alerts-delivery", tenderId],
    queryFn: () => api.alertsDelivery({ tenderId }),
  });

  const filteredSchedule = useMemo(
    () =>
      alerts.schedule.filter((slot) => {
        if (channelFilter !== "all" && slot.channel !== channelFilter) return false;
        if (statusFilter !== "all" && slot.status !== statusFilter) return false;
        return true;
      }),
    [alerts.schedule, channelFilter, statusFilter],
  );

  const tenderTz = alerts.deadline?.tz ?? session.time_zone;

  return (
    <div className="flex flex-col gap-[var(--screen-gap)]">
      <header className="flex flex-col gap-1">
        <h1 className="font-semibold text-2xl leading-tight">{t("alerts.title")}</h1>
        <p className="flex flex-wrap items-center gap-x-3 gap-y-1 text-ink-2 text-sm">
          <span>{alerts.tender_title}</span>
          {alerts.critical && <span className="font-semibold text-ink">{t("desk.critical")}</span>}
        </p>
      </header>

      <Countdown deadline={alerts.deadline} userZone={session.time_zone} />

      <div className="border border-rule-strong bg-sheet px-4 py-2.5 text-ink-2 text-sm">
        <p className="max-w-[var(--prose-measure)]">
          {t("alerts.quietPolicy", { start: alerts.quiet_hours_start, end: alerts.quiet_hours_end })}
        </p>
      </div>

      <IntegrityPanel alerts={alerts} lng={lng} />

      <Panel
        title={t("alerts.scheduleTitle")}
        headerAction={
          <div className="flex flex-wrap items-end gap-3">
            <Field label={t("alerts.filterChannel")}>
              <SelectInput
                value={channelFilter}
                onChange={(e) => setChannelFilter(e.target.value as ScheduledAlert["channel"] | "all")}
              >
                <option value="all">{t("alerts.filterAllChannels")}</option>
                {(["in_app", "os", "ics", "email", "push", "sms"] as const).map((ch) => (
                  <option key={ch} value={ch}>
                    {t(`alerts.channel.${ch}`)}
                  </option>
                ))}
              </SelectInput>
            </Field>
            <Field label={t("alerts.filterStatus")}>
              <SelectInput
                value={statusFilter}
                onChange={(e) => setStatusFilter(e.target.value as ScheduledAlert["status"] | "all")}
              >
                <option value="all">{t("alerts.filterAllStatuses")}</option>
                {(["scheduled", "delivered", "deferred_quiet", "failed", "sent", "cancelled"] as const).map((st) => (
                  <option key={st} value={st}>
                    {t(`alerts.status.${st}`)}
                  </option>
                ))}
              </SelectInput>
            </Field>
          </div>
        }
      >
        {filteredSchedule.length === 0 ? (
          <p className="text-ink-2 text-sm">{t("alerts.noSchedule")}</p>
        ) : (
          <DataTable>
            <thead className="border-rule-strong border-b text-ink-2">
              <tr>
                <th scope="col" className={TH_CLASS}>
                  {t("alerts.colCode")}
                </th>
                <th scope="col" className={TH_CLASS}>
                  {t("alerts.colTime")}
                </th>
                <th scope="col" className={TH_CLASS}>
                  {t("alerts.colChannel")}
                </th>
                <th scope="col" className={TH_CLASS}>
                  {t("alerts.colRecipient")}
                </th>
                <th scope="col" className={TH_CLASS}>
                  {t("alerts.colStatus")}
                </th>
              </tr>
            </thead>
            <tbody>
              {filteredSchedule.map((slot) => (
                <tr
                  key={slot.alert_id}
                  className={`border-rule border-b align-top ${slot.status === "failed" ? "bg-nogo-wash" : ""}`}
                >
                  <th scope="row" className={ROW_TH_CLASS}>
                    <span className="font-mono font-semibold text-xs">{slot.code}</span>
                    <p className="font-normal">{slot.label}</p>
                  </th>
                  <td className={`${TD_CLASS} text-xs`}>
                    <div className="flex flex-col gap-0.5">
                      <p className="font-medium">
                        {formatInstant(slot.scheduled_at, tenderTz, lng)} ({zoneCity(tenderTz, lng)})
                      </p>
                      <p className="text-ink-2">
                        {formatInstant(slot.scheduled_at, slot.recipient_tz, lng)} ({zoneCity(slot.recipient_tz, lng)})
                      </p>
                      {slot.quiet_deferred_to !== null && (
                        <p className="inline-flex items-center gap-1 font-semibold text-mid">
                          <AlertIcon />
                          {t("alerts.deferredTo", {
                            time: formatInstant(slot.quiet_deferred_to, slot.recipient_tz, lng),
                          })}
                        </p>
                      )}
                    </div>
                  </td>
                  <td className={`${TD_CLASS} whitespace-nowrap`}>{t(`alerts.channel.${slot.channel}`)}</td>
                  <td className={TD_CLASS}>
                    <span className="block font-medium">{slot.recipient_person}</span>
                    <span className="block text-ink-2 text-xs">{t(`role.${slot.recipient_role}`)}</span>
                  </td>
                  <td className={TD_CLASS}>
                    <div className="flex flex-col items-start gap-1">
                      <Chip wrap look={ALERT_STATUS_LOOK[slot.status]}>
                        {t(`alerts.status.${slot.status}`)}
                      </Chip>
                      {slot.standby_escalated && (
                        <span className="inline-flex items-center gap-1 font-semibold text-mid text-xs">
                          <AlertIcon />
                          {t("alerts.standbyEscalated")}
                        </span>
                      )}
                      {slot.error_code && (
                        <span className="inline-flex items-center gap-1 font-mono text-nogo text-xs">
                          <BlockedIcon />
                          {slot.error_code}
                        </span>
                      )}
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </DataTable>
        )}
      </Panel>

      <Panel title={t("alerts.deliveryTitle")}>
        <p className="flex max-w-[var(--prose-measure)] items-center gap-2 border border-rule bg-paper px-3 py-2 text-ink-2 text-xs">
          <LockIcon />
          <span>{t("alerts.c12Notice")}</span>
        </p>
        {alerts.deliveries.length === 0 ? (
          <p className="text-ink-2 text-sm">{t("alerts.noDeliveries")}</p>
        ) : (
          <DataTable>
            <thead className="border-rule-strong border-b text-ink-2">
              <tr>
                <th scope="col" className={TH_CLASS}>
                  {t("alerts.colAttemptTime")}
                </th>
                <th scope="col" className={TH_CLASS}>
                  {t("alerts.colCode")}
                </th>
                <th scope="col" className={TH_CLASS}>
                  {t("alerts.colChannel")}
                </th>
                <th scope="col" className={TH_CLASS}>
                  {t("alerts.colRecipient")}
                </th>
                <th scope="col" className={TH_CLASS}>
                  {t("alerts.colOutcome")}
                </th>
                <th scope="col" className={TH_CLASS}>
                  {t("alerts.colErrorCode")}
                </th>
              </tr>
            </thead>
            <tbody>
              {alerts.deliveries.map((attempt) => (
                <tr key={attempt.attempt_id} className="border-rule border-b align-top">
                  <td className={`${TD_CLASS} text-xs`}>
                    {formatInstant(attempt.attempted_at, session.time_zone, lng)}
                  </td>
                  <th scope="row" className={`${ROW_TH_CLASS} font-mono text-xs`}>
                    {attempt.code}
                  </th>
                  <td className={`${TD_CLASS} whitespace-nowrap`}>{t(`alerts.channel.${attempt.channel}`)}</td>
                  <td className={TD_CLASS}>{attempt.recipient_person}</td>
                  <td className={TD_CLASS}>
                    <Chip wrap look={OUTCOME_LOOK[attempt.outcome]}>
                      {t(`alerts.outcome.${attempt.outcome}`)}
                    </Chip>
                  </td>
                  <td className={`${TD_CLASS} font-mono text-ink-2 text-xs`}>{attempt.error_code ?? "—"}</td>
                </tr>
              ))}
            </tbody>
          </DataTable>
        )}
      </Panel>
    </div>
  );
}
