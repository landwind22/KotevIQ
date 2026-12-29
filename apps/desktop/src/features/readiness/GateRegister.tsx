import { useMutation, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { useTranslation } from "react-i18next";
import { countingOf, isEasedByAuthority, isGate } from "../../bindings/gates";
import type { AuthorityDesk, ReqId, Requirement, TenderId } from "../../bindings/schema";
import { useApi, useSession } from "../../shared/core";
import { asLanguage, formatCount, formatInstant } from "../../shared/i18n/format";
import { asOneLine } from "../../shared/one-line";
import { showReply } from "../../shared/reply";
import { Button } from "../../shared/ui/button";
import { Disclosure } from "../../shared/ui/disclosure";
import { Field, TextArea } from "../../shared/ui/field";
import { BlockedIcon, GoIcon } from "../../shared/ui/icons";
import { MoreRows, useFirstRows } from "../../shared/ui/long-list";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";
import { SourceClauseButton } from "../../shared/ui/SourceDrawer";
import { DataTable, ROW_TH_CLASS, TD_CLASS, TH_CLASS } from "../../shared/ui/table";
import { RequirementSelect } from "./RequirementSelect";

/** One task: say by hand that a requirement is a gate, or that it is not. */
function RuleForm({
  tenderId,
  requirements,
  makesGate,
}: {
  tenderId: TenderId;
  requirements: Requirement[];
  makesGate: boolean;
}) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const [reqId, setReqId] = useState<ReqId | null>(null);
  const [reason, setReason] = useState("");
  const chosen = requirements.find((r) => r.req_id === reqId);
  const task = makesGate ? "add" : "remove";
  const save = useMutation({
    mutationFn: (sent: { requirement: Requirement; reason: string }) =>
      api.ruleOnGate({ tenderId, reqId: sent.requirement.req_id, isGate: makesGate, reason: asOneLine(sent.reason) }),
    onSuccess: async (updated, sent) => {
      await showReply(queryClient, ["desk", tenderId], updated);
      // What the person chose or typed while the answer was on its way stays.
      setReqId((now) => (now === sent.requirement.req_id ? null : now));
      setReason((now) => (now === sent.reason ? "" : now));
      for (const queryKey of [
        ["readiness-detail", tenderId],
        ["final-polish", tenderId],
        ["change-trace", tenderId],
        ["my-section"],
      ]) {
        void queryClient.invalidateQueries({ queryKey });
      }
    },
  });
  return (
    <Disclosure title={t(`readiness.gates.${task}.open`)}>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t(`readiness.gates.${task}.body`)}</p>
      <form
        className="flex flex-col gap-3"
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          if (chosen && !save.isPending) save.mutate({ requirement: chosen, reason });
        }}
      >
        <RequirementSelect
          requirements={requirements}
          chosen={chosen}
          onChoose={setReqId}
          hint={t(`readiness.gates.${task}.which`)}
        />
        <Field label={t("readiness.gates.reason")}>
          <TextArea
            rows={2}
            required
            maxLength={200}
            value={reason}
            onChange={(event) => setReason(event.target.value)}
          />
        </Field>
        <Button type="submit" disabled={save.isPending}>
          {t(`readiness.gates.${task}.save`)}
        </Button>
      </form>
      <StatusRegion
        tone="go"
        message={
          save.isSuccess
            ? t(`readiness.gates.${task}.done`, { clause: save.variables.requirement.clause_ref ?? "?" })
            : null
        }
      />
      <InlineAlert message={save.isError ? t("readiness.gates.failed") : null} />
    </Disclosure>
  );
}

/** Every reason why a requirement is a gate, or why it no longer is one. */
function Why({ requirement, desk }: { requirement: Requirement; desk: AuthorityDesk }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const session = useSession();
  const { gate_ruling: ruling, pass_fail, listed_as } = requirement;
  const person = desk.key_holders.find((k) => k.key_id === ruling?.ruled_by)?.person ?? t("bucket.unknownOwner");
  return (
    <ul className="flex flex-col gap-0.5">
      {ruling && (
        <li>
          {t(ruling.is_gate ? "readiness.gates.why.byHand" : "readiness.gates.why.takenAway", {
            person,
            at: formatInstant(ruling.ruled_at, session.time_zone, lng),
            reason: ruling.reason,
          })}
        </li>
      )}
      {pass_fail && <li>{t("readiness.gates.why.tender")}</li>}
      {listed_as !== null && <li>{t("readiness.gates.why.listed", { name: listed_as })}</li>}
    </ul>
  );
}

function State({ requirement, isOpen }: { requirement: Requirement; isOpen: boolean }) {
  const { t } = useTranslation();
  if (!isGate(requirement)) return t("readiness.gates.state.takenAway");
  if (!countingOf(requirement).applies) return t("counting.notApplicable");
  return (
    <span className={`inline-flex items-center gap-1 font-semibold ${isOpen ? "text-nogo" : "text-go"}`}>
      {isOpen ? <BlockedIcon /> : <GoIcon />}
      {t(isOpen ? "readiness.gates.state.open" : "readiness.gates.state.closed")}
    </span>
  );
}

function GateRow({ requirement, desk, isOpen }: { requirement: Requirement; desk: AuthorityDesk; isOpen: boolean }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const section = desk.sections.find((s) => s.section_id === requirement.section_id);
  const lead = desk.key_holders.find((k) => k.key_id === section?.owner_key_id);
  return (
    <tr className={`border-rule border-b align-top ${isOpen ? "bg-nogo-wash" : ""}`}>
      <th scope="row" className={ROW_TH_CLASS}>
        <SourceClauseButton
          docId={requirement.doc_id}
          page={requirement.page}
          label={t("sourceViewer.openShort", {
            clause: requirement.clause_ref ?? "?",
            page: formatCount(requirement.page, lng),
          })}
        />
        <p className="mt-1 max-w-[var(--prose-measure)] font-normal">{requirement.quote}</p>
      </th>
      <td className={`${TD_CLASS} whitespace-nowrap`}>
        <State requirement={requirement} isOpen={isOpen} />
      </td>
      <td className={TD_CLASS}>
        <Why requirement={requirement} desk={desk} />
      </td>
      <td className={TD_CLASS}>
        {section && <span className="block font-semibold">{t(`department.${section.department}`)}</span>}
        <span className="block text-ink-2 text-xs">{lead?.person}</span>
      </td>
    </tr>
  );
}

/** Whether only the Authority can still say something about this gate (C-10). */
const isDecided = (requirement: Requirement) => requirement.gate_ruling !== null || isEasedByAuthority(requirement);

/** The register of what can lose the bid on its own: which clause, why, whose it is, and whether it is closed. */
export function GateRegister({ tenderId, desk }: { tenderId: TenderId; desk: AuthorityDesk }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const { role } = useSession();
  const live = desk.requirements.filter((r) => r.superseded === null);
  const gates = live.filter(isGate);
  const takenAway = live.filter((r) => r.gate_ruling?.is_gate === false);
  const open = new Set(
    desk.readiness.sections.flatMap((s) => s.lines.filter((l) => l.blocks_gate).map((l) => l.req_id)),
  );
  const list = useFirstRows([
    ...gates.filter((r) => open.has(r.req_id)),
    ...gates.filter((r) => !open.has(r.req_id)),
    ...takenAway,
  ]);
  const { status } = desk.tender;
  const canChange = status === "draft" || status === "open" || status === "with_authority";
  return (
    <Panel
      title={t("readiness.gates.title")}
      subtitle={t("readiness.gates.count", {
        open: formatCount(open.size, lng),
        total: formatCount(gates.length, lng),
      })}
    >
      {list.rows.length === 0 ? (
        <p className="text-ink-2 text-sm">{t("readiness.gates.none")}</p>
      ) : (
        <DataTable caption={t("readiness.gates.title")}>
          <thead className="border-rule-strong border-b text-ink-2">
            <tr>
              {(["clause", "state", "why", "owner"] as const).map((column) => (
                <th key={column} scope="col" className={TH_CLASS}>
                  {t(`readiness.gates.column.${column}`)}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {list.rows.map((requirement) => (
              <GateRow
                key={requirement.req_id}
                requirement={requirement}
                desk={desk}
                isOpen={open.has(requirement.req_id)}
              />
            ))}
          </tbody>
        </DataTable>
      )}
      <MoreRows list={list} />
      {canChange && (
        <div className="print:hidden">
          <RuleForm
            tenderId={tenderId}
            requirements={live.filter((r) => !isGate(r) && (role === "authority" || !isDecided(r)))}
            makesGate
          />
          {role === "authority" && <RuleForm tenderId={tenderId} requirements={gates} makesGate={false} />}
        </div>
      )}
    </Panel>
  );
}
