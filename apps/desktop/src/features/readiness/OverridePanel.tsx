import { useMutation, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ReqId, Requirement, RequirementStatus, TenderId } from "../../bindings/schema";
import { useApi } from "../../shared/core";
import { asOneLine } from "../../shared/one-line";
import { Button } from "../../shared/ui/button";
import { Disclosure } from "../../shared/ui/disclosure";
import { Field, SelectInput, TextArea } from "../../shared/ui/field";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { RequirementSelect } from "./RequirementSelect";

const DECIDED = ["met", "partly_met", "not_met", "not_found"] as const satisfies readonly RequirementStatus[];

/** The Authority's own status for one requirement, with the reason that the audit log keeps (C-04, C-10). */
export function OverridePanel({ tenderId, requirements }: { tenderId: TenderId; requirements: Requirement[] }) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const [reqId, setReqId] = useState<ReqId | null>(null);
  const [status, setStatus] = useState<RequirementStatus | "">("");
  const [reason, setReason] = useState("");
  // What the filters hide is no longer chosen, so nobody changes a requirement that is out of sight.
  const chosen = requirements.find((r) => r.req_id === reqId);
  const save = useMutation({
    mutationFn: (sent: { requirement: Requirement; status: RequirementStatus; reason: string }) =>
      api.overrideRequirement({
        tenderId,
        reqId: sent.requirement.req_id,
        status: sent.status,
        reason: sent.reason,
      }),
    onSuccess: () => {
      setReqId(null);
      setStatus("");
      setReason("");
      for (const stale of ["desk", "readiness-detail", "operations", "final-polish", "change-trace"]) {
        void queryClient.invalidateQueries({ queryKey: [stale, tenderId] });
      }
    },
  });
  return (
    <div className="print:hidden">
      <Disclosure title={t("readiness.override.open")}>
        <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("readiness.override.body")}</p>
        <form
          className="flex flex-col gap-3"
          onSubmit={(event: FormEvent) => {
            event.preventDefault();
            if (chosen && status !== "") save.mutate({ requirement: chosen, status, reason: asOneLine(reason) });
          }}
        >
          <RequirementSelect requirements={requirements} chosen={chosen} onChoose={setReqId} />
          <Field label={t("readiness.override.status")}>
            <SelectInput
              required
              value={status}
              onChange={(event) => setStatus(event.target.value as RequirementStatus | "")}
            >
              <option value="">{t("readiness.override.chooseStatus")}</option>
              {DECIDED.map((name) => (
                <option key={name} value={name}>
                  {t(`requirementStatus.${name}`)}
                </option>
              ))}
            </SelectInput>
          </Field>
          <Field label={t("readiness.override.reason")}>
            <TextArea
              rows={2}
              required
              maxLength={200}
              value={reason}
              onChange={(event) => setReason(event.target.value)}
            />
          </Field>
          <Button type="submit" disabled={save.isPending}>
            {t("readiness.override.save")}
          </Button>
        </form>
        <StatusRegion
          tone="go"
          message={
            save.isSuccess
              ? t("readiness.override.done", { clause: save.variables.requirement.clause_ref ?? "?" })
              : null
          }
        />
        <InlineAlert message={save.isError ? t("readiness.override.failed") : null} />
      </Disclosure>
    </div>
  );
}
