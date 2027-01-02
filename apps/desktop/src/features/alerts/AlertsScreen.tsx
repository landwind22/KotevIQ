import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import type { TFunction } from "i18next";
import { type FormEvent, type ReactNode, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import type {
  AlertsDelivery,
  NotificationRoutes,
  NotificationSettings,
  ScheduledAlert,
  SmsEnabled,
  SmsRouteKind,
  StandbyPc,
  TenderId,
} from "../../bindings/schema";
import { useAlertName } from "../../shared/alert-name";
import { useApi, useSession } from "../../shared/core";
import { asLanguage, formatCount, formatInstant, type Language, zoneCity } from "../../shared/i18n/format";
import { Button } from "../../shared/ui/button";
import { Countdown } from "../../shared/ui/Countdown";
import { Chip, type ChipLook } from "../../shared/ui/chip";
import { CheckboxField, Field, SelectInput, TextInput } from "../../shared/ui/field";
import {
  AlertIcon,
  BlockedIcon,
  GoIcon,
  IntermediateIcon,
  LockIcon,
  NoGoIcon,
  UnscoredIcon,
} from "../../shared/ui/icons";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";
import { DataTable, ROW_TH_CLASS, TD_CLASS, TH_CLASS } from "../../shared/ui/table";
import { ZoneInput } from "../../shared/ui/zone-input";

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

type Integrity = AlertsDelivery["sync_integrity"];

const TILE_LOOK = {
  wrong: { icon: BlockedIcon, tile: "border-2 border-nogo bg-nogo-wash", text: "text-nogo" },
  watch: { icon: AlertIcon, tile: "border-2 border-mid bg-mid-wash", text: "text-mid" },
  unknown: { icon: UnscoredIcon, tile: "border-rule bg-paper", text: "text-ink-2" },
  right: { icon: GoIcon, tile: "border-rule bg-paper", text: "text-go" },
};

function IntegrityTile({ look, label, text }: { look: keyof typeof TILE_LOOK; label: string; text: string }) {
  const { icon: Icon, tile, text: colour } = TILE_LOOK[look];
  return (
    <div className={`flex flex-col gap-1 border p-3 text-sm ${tile}`}>
      <dt className="font-medium text-ink-2 text-xs">{label}</dt>
      <dd className={`flex items-center gap-1.5 font-semibold ${colour}`}>
        <Icon />
        {text}
      </dd>
    </div>
  );
}

function ClockTile({ si, lng }: { si: Integrity; lng: Language }) {
  const { t } = useTranslation();
  const offset = si.clock_offset_minutes;
  const label = t("alerts.integrityClock");
  if (si.last_pass_failure === "clock_off") {
    return <IntegrityTile look="wrong" label={label} text={t("alerts.integrityClockRefused")} />;
  }
  if (si.n_19) {
    const signed = offset === null ? null : `${offset >= 0 ? "+" : ""}${formatCount(offset, lng)}`;
    const text = signed === null ? t("alerts.integrityClockSkewUnknown") : t("alerts.integrityClockSkew", { signed });
    return <IntegrityTile look="wrong" label={label} text={text} />;
  }
  if (offset === null) return <IntegrityTile look="unknown" label={label} text={t("alerts.integrityClockUnknown")} />;
  const min = formatCount(offset, lng);
  return <IntegrityTile look="right" label={label} text={t("alerts.integrityClockOk", { min })} />;
}

function LastSyncTile({ si, lng }: { si: Integrity; lng: Language }) {
  const { t } = useTranslation();
  const label = t("alerts.integrityN17");
  const code = si.last_pass_failure ?? t("alerts.contestedFallback");
  const newer =
    si.from_a_newer_app > 0 ? t("alerts.integrityNewerApp", { n: formatCount(si.from_a_newer_app, lng) }) : null;
  const told = (text: string) => (newer === null ? text : `${text} ${newer}`);
  if (si.left_out) {
    const text =
      si.n_17_objects.length > 0
        ? t("alerts.integrityN17Named", { objects: si.n_17_objects.join(", ") })
        : t("alerts.integrityN17Warn", { code });
    return <IntegrityTile look="wrong" label={label} text={told(text)} />;
  }
  if (si.sync_end === "out_of_reach") {
    return <IntegrityTile look={si.n_17 ? "wrong" : "watch"} label={label} text={told(t("alerts.integrityAway"))} />;
  }
  if (si.sync_end === "stopped") {
    const text = told(t("alerts.integrityUnfinished", { code }));
    return <IntegrityTile look={si.n_17 ? "wrong" : "watch"} label={label} text={text} />;
  }
  if (newer !== null) return <IntegrityTile look="watch" label={label} text={newer} />;
  if (si.sync_end === null) return <IntegrityTile look="unknown" label={label} text={t("alerts.integrityNoSync")} />;
  return <IntegrityTile look="right" label={label} text={t("alerts.integrityN17Ok")} />;
}

function IntegrityPanel({ alerts, lng }: { alerts: AlertsDelivery; lng: Language }) {
  const { t } = useTranslation();
  const { sync_integrity: si } = alerts;
  return (
    <Panel title={t("alerts.integrityTitle")}>
      <dl className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
        <ClockTile si={si} lng={lng} />
        <LastSyncTile si={si} lng={lng} />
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
          <dd className="font-medium text-xs">{t(`alerts.store.${si.workpack_store_mode}`)}</dd>
        </div>
      </dl>
    </Panel>
  );
}

/** What will be sent and what was sent first, then where it goes, then the servers that send it. */
export function AlertsScreen({ tenderId }: { tenderId: TenderId }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const session = useSession();
  const alertName = useAlertName();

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
            {alerts.keeps_log && (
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
            )}
          </div>
        }
      >
        <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">
          {t("alerts.quietPolicy", { start: alerts.quiet_hours_start, end: alerts.quiet_hours_end })}
        </p>
        {!alerts.keeps_log && (
          <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("alerts.plannedHere")}</p>
        )}
        {filteredSchedule.length === 0 ? (
          <p className="text-ink-2 text-sm">{t("alerts.noSchedule")}</p>
        ) : (
          <DataTable caption={t("alerts.scheduleTitle")}>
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
                {alerts.keeps_log && (
                  <th scope="col" className={TH_CLASS}>
                    {t("alerts.colStatus")}
                  </th>
                )}
              </tr>
            </thead>
            <tbody>
              {filteredSchedule.map((slot) => (
                <tr
                  key={slot.alert_id}
                  className={`border-rule border-b align-top ${slot.status === "failed" ? "bg-nogo-wash" : ""}`}
                >
                  <th scope="row" className={ROW_TH_CLASS}>
                    <span className="block">{alertName(slot.code)}</span>
                    <span className="block font-normal text-ink-2 text-xs">{slotSubject(slot.subject, t, lng)}</span>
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
                  {alerts.keeps_log && <SlotStatus slot={slot} />}
                </tr>
              ))}
            </tbody>
          </DataTable>
        )}
      </Panel>

      <DeliveryPanel alerts={alerts} />

      <IntegrityPanel alerts={alerts} lng={lng} />

      <NotificationSettingsPanel />

      {session.role === "authority" && (
        <>
          <SmsSwitchPanel />
          <StandbyPcPanel />
          <RouteSettingsPanel />
        </>
      )}
    </div>
  );
}

function slotSubject(subject: ScheduledAlert["subject"], t: TFunction, lng: Language): string {
  switch (subject.kind) {
    case "deadline":
      return t("alerts.subject.deadline");
    case "milestone":
      return subject.name ?? t("alerts.subject.milestone");
    case "clock_skew": {
      const signed = `${subject.offset_minutes >= 0 ? "+" : ""}${formatCount(subject.offset_minutes, lng)}`;
      return t("alerts.subject.clock_skew", { signed });
    }
    case "sync_contested":
      return t("alerts.subject.sync_contested", {
        count: subject.unchecked,
        n: formatCount(subject.unchecked, lng),
      });
  }
}

function SlotStatus({ slot }: { slot: ScheduledAlert }) {
  const { t } = useTranslation();
  return (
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
  );
}

/** What went out, on the PC that sends. Any other PC says where to look, and shows what it sent itself. */
function DeliveryPanel({ alerts }: { alerts: AlertsDelivery }) {
  const { t } = useTranslation();
  const hasRows = alerts.deliveries.length > 0;
  return (
    <Panel title={t("alerts.deliveryTitle")}>
      <p className="flex max-w-[var(--prose-measure)] items-center gap-2 border border-rule bg-paper px-3 py-2 text-ink-2 text-xs">
        <LockIcon />
        <span>{t("alerts.c12Notice")}</span>
      </p>
      {!alerts.keeps_log && (
        <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("alerts.logElsewhere")}</p>
      )}
      {alerts.keeps_log && !hasRows && <p className="text-ink-2 text-sm">{t("alerts.noDeliveries")}</p>}
      {!alerts.keeps_log && hasRows && <p className="text-sm">{t("alerts.sentFromHere")}</p>}
      {hasRows && <DeliveryTable deliveries={alerts.deliveries} />}
    </Panel>
  );
}

function DeliveryTable({ deliveries }: Pick<AlertsDelivery, "deliveries">) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const session = useSession();
  const alertName = useAlertName();
  return (
    <DataTable caption={t("alerts.deliveryTitle")}>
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
        {deliveries.map((attempt) => (
          <tr key={attempt.attempt_id} className="border-rule border-b align-top">
            <td className={`${TD_CLASS} text-xs`}>{formatInstant(attempt.attempted_at, session.time_zone, lng)}</td>
            <th scope="row" className={ROW_TH_CLASS}>
              {alertName(attempt.code)}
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
  );
}

function NotificationSettingsPanel() {
  const { t } = useTranslation();
  const api = useApi();
  const session = useSession();
  const queryClient = useQueryClient();
  const { data: settings } = useSuspenseQuery({
    queryKey: ["notification-settings"],
    queryFn: () => api.notificationSettings(),
  });
  const [email, setEmail] = useState(settings.email ?? "");
  const [push, setPush] = useState(settings.push_endpoint ?? "");
  const [sms, setSms] = useState(settings.sms_number ?? "");
  const [zone, setZone] = useState(settings.time_zone);
  const [bidManager, setBidManager] = useState(settings.bid_manager);
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const save = useMutation({
    mutationFn: () =>
      api.saveNotificationSettings({
        email: email.trim() || null,
        pushEndpoint: push.trim() || null,
        smsNumber: sms.trim() || null,
        timeZone: zone.trim(),
        bidManager,
      }),
    onSuccess: (saved: NotificationSettings) => {
      setEmail(saved.email ?? "");
      setPush(saved.push_endpoint ?? "");
      setSms(saved.sms_number ?? "");
      setZone(saved.time_zone);
      setBidManager(saved.bid_manager);
      setErrorMsg(null);
      setNotice(t("alerts.settingsSaved"));
      void queryClient.invalidateQueries({ queryKey: ["notification-settings"] });
    },
    onError: () => {
      setNotice(null);
      setErrorMsg(t("alerts.settingsFailed"));
    },
  });

  return (
    <Panel title={t("alerts.settingsTitle")}>
      <form
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          save.mutate();
        }}
        className="flex flex-col gap-3"
      >
        <div className="grid items-end gap-3 sm:grid-cols-2">
          <Field label={t("alerts.emailLabel")}>
            <TextInput
              type="email"
              autoComplete="email"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              className="w-full"
            />
          </Field>
          <Field label={t("alerts.pushLabel")}>
            <TextInput
              type="text"
              spellCheck={false}
              value={push}
              onChange={(e) => setPush(e.target.value)}
              className="w-full"
            />
          </Field>
          <Field label={t("alerts.smsLabel")}>
            <TextInput
              type="tel"
              autoComplete="tel"
              value={sms}
              onChange={(e) => setSms(e.target.value)}
              className="w-full"
            />
          </Field>
          <Field label={t("alerts.zoneLabel")}>
            <ZoneInput value={zone} onChange={(e) => setZone(e.target.value)} className="w-full" />
          </Field>
        </div>
        {/* The Authority always gets them, so there is nothing to tick. */}
        {session.role === "bid_manager" && (
          <CheckboxField label={t("alerts.bidManagerLabel")} checked={bidManager} onChange={setBidManager} />
        )}
        <Button type="submit" disabled={save.isPending}>
          {t("alerts.saveSettings")}
        </Button>
      </form>
      <StatusRegion tone="go" message={notice} />
      <InlineAlert message={errorMsg} />
    </Panel>
  );
}

function SmsSwitchPanel() {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const { data } = useSuspenseQuery({
    queryKey: ["sms-enabled"],
    queryFn: () => api.smsEnabled(),
  });
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const save = useMutation({
    mutationFn: (enabled: boolean) => api.setSmsEnabled({ enabled }),
    onSuccess: (saved: SmsEnabled) => {
      setErrorMsg(null);
      setNotice(saved.enabled ? t("alerts.smsOn") : t("alerts.smsOff"));
      void queryClient.invalidateQueries({ queryKey: ["sms-enabled"] });
    },
    onError: () => {
      setNotice(null);
      setErrorMsg(t("alerts.smsSwitchFailed"));
    },
  });
  return (
    <Panel title={t("alerts.smsSwitchTitle")}>
      <CheckboxField
        label={t("alerts.smsSwitchLabel")}
        checked={data.enabled}
        onChange={(enabled) => save.mutate(enabled)}
      />
      <StatusRegion tone="go" message={notice} />
      <InlineAlert message={errorMsg} />
    </Panel>
  );
}

function StandbyPcPanel() {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const { data: standby } = useSuspenseQuery({
    queryKey: ["standby-pc"],
    queryFn: () => api.standbyPc(),
  });
  const { data: directory } = useSuspenseQuery({
    queryKey: ["directory"],
    queryFn: () => api.directoryView(),
  });
  const [choice, setChoice] = useState(standby.device_id ?? "");
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const candidates = directory.devices.filter((row) => row.status === "active" && row.role !== "authority");
  const save = useMutation({
    mutationFn: (deviceId: string | null) => api.setStandbyPc({ deviceId }),
    onSuccess: (saved: StandbyPc) => {
      setErrorMsg(null);
      setChoice(saved.device_id ?? "");
      setNotice(t("alerts.standbySaved"));
      void queryClient.invalidateQueries({ queryKey: ["standby-pc"] });
    },
    onError: () => {
      setNotice(null);
      setErrorMsg(t("alerts.standbyFailed"));
    },
  });
  return (
    <Panel title={t("alerts.standbyTitle")}>
      <Field label={t("alerts.standbyLabel")}>
        <SelectInput value={choice} onChange={(event) => setChoice(event.target.value)} className="w-full">
          <option value="">{t("alerts.standbyNone")}</option>
          {candidates.map((row) => (
            <option key={row.device_id} value={row.device_id}>
              {t("alerts.standbyPerson", {
                person: row.person ?? row.fingerprint_code,
                role: t(`role.${row.role}`),
              })}
            </option>
          ))}
        </SelectInput>
      </Field>
      <Button type="button" disabled={save.isPending} onClick={() => save.mutate(choice === "" ? null : choice)}>
        {t("alerts.standbySave")}
      </Button>
      <StatusRegion tone="go" message={notice} />
      <InlineAlert message={errorMsg} />
    </Panel>
  );
}

const SMS_ORDER_PRESETS = [
  { key: "abc", labelKey: "alerts.smsOrderAbc", order: ["sms_android", "sms_modem", "sms_aggregator"] },
  { key: "acb", labelKey: "alerts.smsOrderAcb", order: ["sms_android", "sms_aggregator", "sms_modem"] },
  { key: "bac", labelKey: "alerts.smsOrderBac", order: ["sms_modem", "sms_android", "sms_aggregator"] },
  { key: "bca", labelKey: "alerts.smsOrderBca", order: ["sms_modem", "sms_aggregator", "sms_android"] },
  { key: "cab", labelKey: "alerts.smsOrderCab", order: ["sms_aggregator", "sms_android", "sms_modem"] },
  { key: "cba", labelKey: "alerts.smsOrderCba", order: ["sms_aggregator", "sms_modem", "sms_android"] },
] as const satisfies readonly {
  key: string;
  labelKey: string;
  order: readonly [SmsRouteKind, SmsRouteKind, SmsRouteKind];
}[];

type SmsOrderPresetKey = (typeof SMS_ORDER_PRESETS)[number]["key"];

function presetKeyFor(order: readonly SmsRouteKind[]): SmsOrderPresetKey {
  return SMS_ORDER_PRESETS.find((preset) => preset.order.every((item, index) => item === order[index]))?.key ?? "abc";
}

function orderForPreset(key: string): SmsRouteKind[] {
  const preset = SMS_ORDER_PRESETS.find((item) => item.key === key) ?? SMS_ORDER_PRESETS[0];
  return [...preset.order];
}

function RouteGroup({ title, children }: { title: string; children: ReactNode }) {
  return (
    <fieldset className="min-w-0">
      <legend className="mb-2 font-semibold text-sm">{title}</legend>
      <div className="grid items-end gap-3 sm:grid-cols-2">{children}</div>
    </fieldset>
  );
}

function RouteSettingsPanel() {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const { data: routes } = useSuspenseQuery({
    queryKey: ["notification-routes"],
    queryFn: () => api.notificationRoutes(),
  });
  const [smtpHost, setSmtpHost] = useState(routes.smtp_host ?? "");
  const [smtpPort, setSmtpPort] = useState(routes.smtp_port === null ? "" : String(routes.smtp_port));
  const [smtpUser, setSmtpUser] = useState(routes.smtp_user ?? "");
  const [smtpPass, setSmtpPass] = useState("");
  const [smtpFrom, setSmtpFrom] = useState(routes.smtp_from ?? "");
  const [ntfyUrl, setNtfyUrl] = useState(routes.ntfy_url ?? "");
  const [ntfyToken, setNtfyToken] = useState("");
  const [smsUrl, setSmsUrl] = useState(routes.sms_url ?? "");
  const [smsUser, setSmsUser] = useState(routes.sms_user ?? "");
  const [smsPass, setSmsPass] = useState("");
  const [modemPort, setModemPort] = useState(routes.modem_port ?? "");
  const [smsOrderPreset, setSmsOrderPreset] = useState<string>(presetKeyFor(routes.sms_order));
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const apply = (saved: NotificationRoutes) => {
    setSmtpHost(saved.smtp_host ?? "");
    setSmtpPort(saved.smtp_port === null ? "" : String(saved.smtp_port));
    setSmtpUser(saved.smtp_user ?? "");
    setSmtpFrom(saved.smtp_from ?? "");
    setNtfyUrl(saved.ntfy_url ?? "");
    setSmsUrl(saved.sms_url ?? "");
    setSmsUser(saved.sms_user ?? "");
    setModemPort(saved.modem_port ?? "");
    setSmsOrderPreset(presetKeyFor(saved.sms_order));
    setSmtpPass("");
    setNtfyToken("");
    setSmsPass("");
  };
  const save = useMutation({
    mutationFn: () => {
      const port = smtpPort.trim();
      return api.saveNotificationRoutes({
        smtpHost: smtpHost.trim() || null,
        smtpPort: port.length === 0 ? null : Number.parseInt(port, 10),
        smtpUser: smtpUser.trim() || null,
        smtpPass: smtpPass.trim() || null,
        smtpFrom: smtpFrom.trim() || null,
        ntfyUrl: ntfyUrl.trim() || null,
        ntfyToken: ntfyToken.trim() || null,
        smsUrl: smsUrl.trim() || null,
        smsUser: smsUser.trim() || null,
        smsPass: smsPass.trim() || null,
        modemPort: modemPort.trim() || null,
        smsOrder: orderForPreset(smsOrderPreset),
      });
    },
    onSuccess: (saved) => {
      setErrorMsg(null);
      apply(saved);
      setNotice(t("alerts.routesSaved"));
      void queryClient.invalidateQueries({ queryKey: ["notification-routes"] });
    },
    onError: () => {
      setNotice(null);
      setErrorMsg(t("alerts.routesFailed"));
    },
  });
  const test = useMutation({
    mutationFn: (channel: string) => api.testNotificationRoute({ channel }),
    onSuccess: () => {
      setErrorMsg(null);
      setNotice(t("alerts.routeTested"));
    },
    onError: () => {
      setNotice(null);
      setErrorMsg(t("alerts.routesFailed"));
    },
  });
  const healthCheck = useMutation({
    mutationFn: () => api.checkSmsHealth(),
    onSuccess: () => {
      setErrorMsg(null);
      setNotice(t("alerts.smsHealthChecked"));
      void queryClient.invalidateQueries({ queryKey: ["notification-routes"] });
    },
    onError: () => {
      setNotice(null);
      setErrorMsg(t("alerts.routesFailed"));
    },
  });
  const health = routes.sms_health;
  return (
    <Panel title={t("alerts.routesTitle")}>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("alerts.routesBody")}</p>
      <form
        className="flex flex-col gap-3"
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          save.mutate();
        }}
      >
        <RouteGroup title={t("alerts.routesEmail")}>
          <Field label={t("alerts.smtpHostLabel")}>
            <TextInput value={smtpHost} onChange={(event) => setSmtpHost(event.target.value)} className="w-full" />
          </Field>
          <Field label={t("alerts.smtpPortLabel")}>
            <TextInput
              type="number"
              min={1}
              max={65535}
              value={smtpPort}
              onChange={(event) => setSmtpPort(event.target.value)}
              className="w-full"
            />
          </Field>
          <Field label={t("alerts.smtpUserLabel")}>
            <TextInput value={smtpUser} onChange={(event) => setSmtpUser(event.target.value)} className="w-full" />
          </Field>
          <Field label={t("alerts.smtpPassLabel")}>
            <TextInput
              type="password"
              autoComplete="off"
              value={smtpPass}
              onChange={(event) => setSmtpPass(event.target.value)}
              className="w-full"
            />
          </Field>
          <Field label={t("alerts.smtpFromLabel")}>
            <TextInput value={smtpFrom} onChange={(event) => setSmtpFrom(event.target.value)} className="w-full" />
          </Field>
        </RouteGroup>
        <p className="text-ink-2 text-sm">
          {routes.smtp_password_set ? t("alerts.smtpPasswordSet") : t("alerts.smtpPasswordUnset")}
        </p>
        <RouteGroup title={t("alerts.routesPush")}>
          <Field label={t("alerts.ntfyUrlLabel")}>
            <TextInput value={ntfyUrl} onChange={(event) => setNtfyUrl(event.target.value)} className="w-full" />
          </Field>
          <Field label={t("alerts.ntfyTokenLabel")}>
            <TextInput
              type="password"
              autoComplete="off"
              value={ntfyToken}
              onChange={(event) => setNtfyToken(event.target.value)}
              className="w-full"
            />
          </Field>
        </RouteGroup>
        <RouteGroup title={t("alerts.routesSms")}>
          <Field label={t("alerts.smsUrlLabel")}>
            <TextInput value={smsUrl} onChange={(event) => setSmsUrl(event.target.value)} className="w-full" />
          </Field>
          <Field label={t("alerts.smsUserLabel")}>
            <TextInput value={smsUser} onChange={(event) => setSmsUser(event.target.value)} className="w-full" />
          </Field>
          <Field label={t("alerts.smsPassLabel")}>
            <TextInput
              type="password"
              autoComplete="off"
              value={smsPass}
              onChange={(event) => setSmsPass(event.target.value)}
              className="w-full"
            />
          </Field>
          <Field label={t("alerts.modemPortLabel")}>
            <TextInput value={modemPort} onChange={(event) => setModemPort(event.target.value)} className="w-full" />
          </Field>
          <Field label={t("alerts.smsOrderLabel")}>
            <SelectInput
              value={smsOrderPreset}
              onChange={(event) => setSmsOrderPreset(event.target.value)}
              className="w-full"
            >
              {SMS_ORDER_PRESETS.map((preset) => (
                <option key={preset.key} value={preset.key}>
                  {t(preset.labelKey)}
                </option>
              ))}
            </SelectInput>
          </Field>
        </RouteGroup>
        <Button type="submit" disabled={save.isPending}>
          {t("alerts.saveRoutes")}
        </Button>
      </form>
      <div className="flex flex-wrap gap-2">
        <Button type="button" onClick={() => test.mutate("email")} disabled={test.isPending}>
          {t("alerts.testEmail")}
        </Button>
        <Button type="button" onClick={() => test.mutate("push")} disabled={test.isPending}>
          {t("alerts.testPush")}
        </Button>
        <Button type="button" onClick={() => test.mutate("sms")} disabled={test.isPending}>
          {t("alerts.testSms")}
        </Button>
        <Button type="button" onClick={() => healthCheck.mutate()} disabled={healthCheck.isPending}>
          {t("alerts.checkSmsHealth")}
        </Button>
      </div>
      <div className="space-y-1 text-ink-2 text-sm">
        <p>{t("alerts.smsHealthGateway", { status: t(`alerts.healthStatus.${health.android_gateway}`) })}</p>
        <p>
          {t("alerts.smsHealthModem", { status: t(`alerts.healthStatus.${health.modem}`) })}
          {health.modem_signal === null ? "" : ` (${t("alerts.smsHealthSignal", { rssi: health.modem_signal })})`}
        </p>
      </div>
      <StatusRegion tone="go" message={notice} />
      <InlineAlert message={errorMsg} />
    </Panel>
  );
}
