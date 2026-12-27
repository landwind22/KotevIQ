import { useMutation, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { useTranslation } from "react-i18next";
import type { Deadline, ReadinessDetail, TenderId, UtcMillis } from "../../bindings/schema";
import { useApi, useNow } from "../../shared/core";
import { asLanguage, formatInstant, readWallTime, wallTime, zoneCity } from "../../shared/i18n/format";
import { Button } from "../../shared/ui/button";
import { Disclosure } from "../../shared/ui/disclosure";
import { Field, SelectInput, TextInput } from "../../shared/ui/field";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";

type Milestone = ReadinessDetail["milestones"][number];

/** The Authority sets an internal milestone, or changes one (N-03). Times are on the clock of the tender. */
export function MilestoneForm({
  tenderId,
  milestones,
  deadline,
}: {
  tenderId: TenderId;
  milestones: Milestone[];
  deadline: Deadline;
}) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const now = useNow();
  const queryClient = useQueryClient();
  const [changed, setChanged] = useState<Milestone | null>(null);
  const [name, setName] = useState("");
  const [local, setLocal] = useState("");
  const typed = readWallTime(local, deadline.tz);
  const at = "at" in typed ? typed.at : null;

  const show = (milestone: Milestone | null) => {
    setChanged(milestone);
    setName(milestone?.label ?? "");
    setLocal(milestone ? wallTime(milestone.due_at, deadline.tz) : "");
  };
  const save = useMutation({
    mutationFn: (sent: { name: string; dueMs: UtcMillis }) =>
      api.setMilestone({ tenderId, milestoneId: changed?.milestone_id ?? null, ...sent }),
    onSuccess: (updated) => {
      queryClient.setQueryData(["readiness-detail", tenderId], updated);
      show(null);
    },
  });
  const problem = () => {
    if (typed.kind === "skipped") return t("operations.deadline.skippedTime", { city: zoneCity(deadline.tz, lng) });
    if (at !== null && at <= now) return t("readiness.milestone.past");
    if (at !== null && at >= deadline.at) return t("readiness.milestone.afterDeadline");
    return save.isError ? t("readiness.milestone.failed") : null;
  };
  const ready = at !== null && at > now && at < deadline.at && name.trim() !== "";

  return (
    <div className="print:hidden">
      <Disclosure title={t("readiness.milestone.open")}>
        <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("readiness.milestone.body")}</p>
        <form
          className="flex flex-col items-start gap-3"
          onSubmit={(event: FormEvent) => {
            event.preventDefault();
            if (ready) save.mutate({ name: name.trim(), dueMs: at });
          }}
        >
          {milestones.length > 0 && (
            <Field label={t("readiness.milestone.which")} className="self-stretch">
              <SelectInput
                value={changed?.milestone_id ?? ""}
                onChange={(event) => show(milestones.find((m) => m.milestone_id === event.target.value) ?? null)}
              >
                <option value="">{t("readiness.milestone.new")}</option>
                {milestones.map((m) => (
                  <option key={m.milestone_id} value={m.milestone_id}>
                    {m.label}
                  </option>
                ))}
              </SelectInput>
            </Field>
          )}
          <Field label={t("readiness.milestone.name")} className="self-stretch">
            <TextInput
              type="text"
              required
              maxLength={200}
              value={name}
              onChange={(event) => setName(event.target.value)}
            />
          </Field>
          <Field
            label={t("readiness.milestone.due")}
            hint={t("readiness.milestone.dueHint", { city: zoneCity(deadline.tz, lng) })}
          >
            <TextInput
              type="datetime-local"
              required
              value={local}
              onChange={(event) => setLocal(event.target.value)}
            />
          </Field>
          <Button type="submit" disabled={!ready || save.isPending}>
            {t("readiness.milestone.save")}
          </Button>
        </form>
        <InlineAlert message={problem()} />
        <StatusRegion
          tone="go"
          message={
            save.isSuccess
              ? t("readiness.milestone.done", {
                  name: save.variables.name,
                  time: formatInstant(save.variables.dueMs, deadline.tz, lng),
                })
              : null
          }
        />
      </Disclosure>
    </div>
  );
}
