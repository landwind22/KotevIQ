import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { AuthorityDesk, ReqId, Requirement, SectionId, TenderId } from "../../bindings/schema";
import { useApi, useSession } from "../../shared/core";
import { showReply } from "../../shared/reply";
import { ConfirmButton } from "../../shared/ui/confirm";
import { Disclosure } from "../../shared/ui/disclosure";
import { Field, SelectInput } from "../../shared/ui/field";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { RequirementSelect } from "./RequirementSelect";

type Section = AuthorityDesk["sections"][number];

/** Sends a requirement that the rules put in the wrong section to the right one (FR-03). */
export function MoveRequirementPanel({
  tenderId,
  desk,
  requirements,
}: {
  tenderId: TenderId;
  desk: AuthorityDesk;
  requirements: Requirement[];
}) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const { role } = useSession();
  const [reqId, setReqId] = useState<ReqId | null>(null);
  const [sectionId, setSectionId] = useState<SectionId | null>(null);
  // What the filters hide is no longer chosen, so nobody moves a requirement that is out of sight.
  const chosen = requirements.find((r) => r.req_id === reqId);
  const from = desk.sections.find((s) => s.section_id === chosen?.section_id);
  const others = desk.sections.filter((s) => s !== from);
  const to = others.find((s) => s.section_id === sectionId);
  // A move drops the status, and only the Authority may undo one that the Authority set (C-10).
  const decided = chosen !== undefined && chosen.override_reason !== null && role !== "authority";
  const personOf = (section: Section) =>
    desk.key_holders.find((k) => k.key_id === section.owner_key_id)?.person ?? t("bucket.unknownOwner");

  const move = useMutation({
    mutationFn: (sent: { requirement: Requirement; to: Section }) =>
      api.moveRequirement({ tenderId, reqId: sent.requirement.req_id, toSectionId: sent.to.section_id }),
    onSuccess: async (updated) => {
      await showReply(queryClient, ["desk", tenderId], updated);
      setReqId(null);
      setSectionId(null);
      for (const queryKey of [
        ["readiness-detail", tenderId],
        ["operations", tenderId],
        ["final-polish", tenderId],
        ["change-trace", tenderId],
        ["my-section"],
      ]) {
        void queryClient.invalidateQueries({ queryKey });
      }
    },
  });

  return (
    <div className="print:hidden">
      <Disclosure title={t("readiness.move.open")}>
        {desk.tender.status === "approved" ? (
          <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("readiness.move.released")}</p>
        ) : (
          <>
            <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("readiness.move.body")}</p>
            <RequirementSelect requirements={requirements} chosen={chosen} onChoose={setReqId} />
            {decided && (
              <p className="max-w-[var(--prose-measure)] font-semibold text-sm">{t("readiness.move.decided")}</p>
            )}
            <Field
              label={t("readiness.move.section")}
              hint={from && t("readiness.move.now", { section: t(`department.${from.department}`) })}
            >
              <SelectInput
                required
                value={to?.section_id ?? ""}
                onChange={(event) => setSectionId(event.target.value as SectionId)}
              >
                <option value="">{t("readiness.move.chooseSection")}</option>
                {others.map((section) => (
                  <option key={section.section_id} value={section.section_id}>
                    {t(`department.${section.department}`)}, {personOf(section)}
                  </option>
                ))}
              </SelectInput>
            </Field>
            <div>
              <ConfirmButton
                title={t("readiness.move.confirmTitle", { clause: chosen?.clause_ref ?? "?" })}
                body={t("readiness.move.confirmBody", {
                  from: from && t(`department.${from.department}`),
                  to: to && t(`department.${to.department}`),
                  person: to && personOf(to),
                })}
                confirmLabel={t("readiness.move.save")}
                onConfirm={() => {
                  if (chosen && to) move.mutate({ requirement: chosen, to });
                }}
                disabled={!chosen || !to || decided || move.isPending}
              >
                {t("readiness.move.save")}
              </ConfirmButton>
            </div>
          </>
        )}
        <StatusRegion
          tone="go"
          message={
            move.isSuccess
              ? t("readiness.move.done", {
                  clause: move.variables.requirement.clause_ref ?? "?",
                  to: t(`department.${move.variables.to.department}`),
                })
              : null
          }
        />
        <InlineAlert message={move.isError ? t("readiness.move.failed") : null} />
      </Disclosure>
    </div>
  );
}
