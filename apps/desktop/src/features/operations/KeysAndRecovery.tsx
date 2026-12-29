import { useMutation } from "@tanstack/react-query";
import { type FormEvent, type ReactNode, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import type { AuthorityDesk, RecoveryKit, TakeOverProposal, TenderId } from "../../bindings/schema";
import { useApi, useSession } from "../../shared/core";
import { asLanguage, formatInstant, readWallTime, zoneCity } from "../../shared/i18n/format";
import { Button } from "../../shared/ui/button";
import { ConfirmSubmit } from "../../shared/ui/confirm";
import { Disclosure } from "../../shared/ui/disclosure";
import { CodeInput, Field, FileInput, TextInput } from "../../shared/ui/field";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";
import { RecoverySheets } from "../../shared/ui/recovery-sheets";
import { useStepFocus } from "../../shared/ui/steps";
import { type ListedPc, PcChecklist, PcPicker, splitIds, useListedPcs, usePcName } from "./pcs";
import { RepeatedTime } from "./repeated-time";

type Tender = AuthorityDesk["tender"];

interface TaskProps {
  tenderId: TenderId;
  onUpdated: () => void;
}

/** What the core said no to, in words that say what to do next. */
function useProblemText(): (error: unknown) => string {
  const { t } = useTranslation();
  return (error) => {
    const code = error instanceof CoreRefusal ? error.code : "refused";
    switch (code) {
      case "denied":
        return t("error.notStored");
      case "not_allowed":
      case "unavailable":
      case "code_mistyped":
      case "code_mismatch":
      case "directory_refused":
      case "not_synced_before_the_loss":
      case "take_over_unsealable":
      case "key_not_committed":
      case "creation_does_not_open":
      case "recovery_pull_failed":
        return t(`operations.keys.problem.${code}`);
      default:
        return t("operations.keys.problem.refused");
    }
  };
}

/** What an act came to. A problem is something the person still has to deal with. */
interface Said {
  notice: string | null;
  problem: string | null;
}
const good = (notice: string | null): Said => ({ notice, problem: null });
const bad = (problem: string): Said => ({ notice: null, problem });

/**
 * One act of the core. `finish` clears what was typed and says what happened. `refused` has its own words for some of
 * the refusals.
 */
function useTask<Reply>(
  act: () => Promise<Reply>,
  finish: (reply: Reply) => string | null | Said,
  refused: (code: string) => string | null = () => null,
) {
  const problemText = useProblemText();
  const [outcome, setOutcome] = useState(good(null));
  const { mutate, isPending } = useMutation({
    mutationFn: act,
    onMutate: () => setOutcome(good(null)),
    onSuccess: (reply) => {
      const said = finish(reply);
      setOutcome(typeof said === "object" && said !== null ? said : good(said));
    },
    onError: (error) => {
      const own = error instanceof CoreRefusal ? refused(error.code) : null;
      setOutcome(bad(own ?? problemText(error)));
    },
  });
  return { start: () => mutate(), pending: isPending, clear: () => setOutcome(good(null)), ...outcome };
}

function Outcome({ notice, problem }: Said) {
  return (
    <>
      <StatusRegion tone="go" message={notice} />
      <InlineAlert message={problem} />
    </>
  );
}

function When({ children }: { children: ReactNode }) {
  return <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{children}</p>;
}

function TaskForm({ onSubmit, children }: { onSubmit: () => void; children: ReactNode }) {
  return (
    <form
      className="flex flex-col gap-3"
      onSubmit={(event: FormEvent) => {
        event.preventDefault();
        onSubmit();
      }}
    >
      {children}
    </form>
  );
}

const NO_SHARES = { firstShare: "", secondShare: "" };
type Shares = typeof NO_SHARES;

/** Two printed shares, from two of the three people who hold one. */
function ShareFields({ shares, onChange }: { shares: Shares; onChange: (shares: Shares) => void }) {
  const { t } = useTranslation();
  return (
    <div className="grid gap-3 lg:grid-cols-2">
      <Field label={t("operations.keys.firstShare")} hint={t("operations.keys.sharesHint")}>
        <CodeInput
          required
          value={shares.firstShare}
          onChange={(event) => onChange({ ...shares, firstShare: event.target.value })}
        />
      </Field>
      <Field label={t("operations.keys.secondShare")} className="lg:justify-end">
        <CodeInput
          required
          value={shares.secondShare}
          onChange={(event) => onChange({ ...shares, secondShare: event.target.value })}
        />
      </Field>
    </div>
  );
}

const typed = (shares: Shares): Shares => ({
  firstShare: shares.firstShare.trim(),
  secondShare: shares.secondShare.trim(),
});

function LostPcTask({ tenderId, pcs }: { tenderId: TenderId; pcs: ListedPc[] }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const userZone = useSession().time_zone;
  const city = zoneCity(userZone, lng);
  const api = useApi();
  const [lost, setLost] = useState("");
  const [lostAt, setLostAt] = useState("");
  const [successor, setSuccessor] = useState("");
  const [proposal, setProposal] = useState<TakeOverProposal | null>(null);
  const loss = readWallTime(lostAt, userZone);
  const at = "at" in loss ? loss.at : null;
  const task = useTask(
    () => {
      // A code left from another loss would be read aloud as the answer to this one.
      setProposal(null);
      if (at === null) throw new Error("no such time");
      return api.takeOverProposal({ tenderId, lost, lostAt: at, successor });
    },
    (reply) => {
      setProposal(reply);
      return null;
    },
  );
  const authorities = pcs.filter((pc) => pc.role === "authority");
  return (
    <Disclosure title={t("operations.keys.lost.title")}>
      <When>{t("operations.keys.lost.when")}</When>
      <TaskForm onSubmit={task.start}>
        <PcPicker label={t("operations.keys.lost.lostLabel")} pcs={authorities} value={lost} onChange={setLost} />
        <Field label={t("operations.keys.lost.atLabel")} hint={t("operations.keys.lost.atHint", { city })}>
          <TextInput
            type="datetime-local"
            value={lostAt}
            onChange={(event) => setLostAt(event.target.value)}
            required
          />
        </Field>
        {at !== null && (
          <div className="flex flex-col gap-0.5 text-sm">
            <p>{t("countdown.yours", { time: formatInstant(at, userZone, lng), city })}</p>
            {loss.kind === "twice" && <RepeatedTime />}
          </div>
        )}
        {loss.kind === "skipped" && <InlineAlert message={t("operations.deadline.skippedTime", { city })} />}
        <PcPicker
          label={t("operations.keys.lost.successorLabel")}
          pcs={authorities.filter((pc) => pc.status === "active")}
          value={successor}
          onChange={setSuccessor}
        />
        <Button type="submit" disabled={task.pending || loss.kind === "skipped"}>
          {t("operations.keys.lost.button")}
        </Button>
      </TaskForm>
      <Outcome {...task} />
      <div role="status">{proposal && <Proposal proposal={proposal} pcs={pcs} />}</div>
    </Disclosure>
  );
}

function Proposal({ proposal, pcs }: { proposal: TakeOverProposal; pcs: ListedPc[] }) {
  const { t } = useTranslation();
  const nameOf = usePcName(pcs);
  const { keep_code: code, review } = proposal;
  return (
    <div className="flex flex-col gap-3 text-sm">
      <p className="max-w-[var(--prose-measure)]">{t("operations.keys.lost.code")}</p>
      <p className="wrap-anywhere font-mono font-semibold text-base">{code}</p>
      <h4 className="font-semibold">{t("operations.keys.lost.reviewTitle")}</h4>
      <p className="max-w-[var(--prose-measure)]">
        {t(review.length > 0 ? "operations.keys.lost.reviewBody" : "operations.keys.lost.reviewNone")}
      </p>
      {review.length > 0 && (
        <ul className="wrap-anywhere">
          {review.map((deviceId) => (
            <li key={deviceId}>{nameOf(deviceId)}</li>
          ))}
        </ul>
      )}
    </div>
  );
}

function RecoverKeysTask({ tenderId, onUpdated }: TaskProps) {
  const { t } = useTranslation();
  const api = useApi();
  const [file, setFile] = useState<File | null>(null);
  const [code, setCode] = useState("");
  const [shares, setShares] = useState(NO_SHARES);
  const task = useTask(
    async () => {
      if (file === null) throw new Error("no directory");
      const oldDirectory = await file.arrayBuffer();
      return api.recoverKeys({ tenderId, oldDirectory, oldCode: code.trim(), ...typed(shares) });
    },
    ({ epochs, refused_count }) => {
      setShares(NO_SHARES);
      onUpdated();
      return epochs.length > 0 && refused_count === 0
        ? t("operations.keys.recover.done")
        : bad(t("operations.keys.recover.partly"));
    },
  );
  return (
    <Disclosure title={t("operations.keys.recover.title")}>
      <When>{t("operations.keys.recover.when")}</When>
      <TaskForm onSubmit={task.start}>
        <Field label={t("operations.keys.recover.directoryLabel")}>
          <FileInput required onChange={(event) => setFile(event.target.files?.[0] ?? null)} />
        </Field>
        <Field label={t("operations.keys.recover.codeLabel")} hint={t("operations.keys.recover.codeHint")}>
          <CodeInput required value={code} onChange={(event) => setCode(event.target.value)} />
        </Field>
        <ShareFields shares={shares} onChange={setShares} />
        <Button type="submit" disabled={task.pending}>
          {t("operations.keys.recover.button")}
        </Button>
      </TaskForm>
      <Outcome {...task} />
    </Disclosure>
  );
}

function TakeOverTask({ tenderId, onUpdated, pcs }: TaskProps & { pcs: ListedPc[] }) {
  const { t } = useTranslation();
  const api = useApi();
  const nameOf = usePcName(pcs);
  const [code, setCode] = useState("");
  const [chosen, setChosen] = useState<string[]>([]);
  const [others, setOthers] = useState("");
  const [shares, setShares] = useState(NO_SHARES);
  const [missing, setMissing] = useState(false);
  const [asking, setAsking] = useState(false);
  const removed = [...chosen, ...splitIds(others)];
  const task = useTask(
    () => api.takeOver({ tenderId, keepCode: code.trim(), removed, ...typed(shares) }),
    () => {
      setShares(NO_SHARES);
      onUpdated();
      return t("operations.keys.done");
    },
  );
  return (
    <Disclosure title={t("operations.keys.takeOver.title")}>
      <When>{t("operations.keys.takeOver.when")}</When>
      <TaskForm
        onSubmit={() => {
          setMissing(removed.length === 0);
          setAsking(removed.length > 0);
        }}
      >
        <Field label={t("operations.keys.takeOver.codeLabel")}>
          <CodeInput required value={code} onChange={(event) => setCode(event.target.value)} />
        </Field>
        <PcChecklist
          legend={t("operations.keys.takeOver.removedLabel")}
          hint={t("operations.keys.takeOver.removedHint")}
          // The one active Authority a directory can list is the PC that takes over.
          pcs={pcs.filter((pc) => pc.role !== "authority" || pc.status !== "active")}
          chosen={chosen}
          onChange={setChosen}
        />
        <Field label={t("operations.keys.otherPcsLabel")} hint={t("operations.keys.otherPcHint")}>
          <CodeInput value={others} onChange={(event) => setOthers(event.target.value)} />
        </Field>
        <InlineAlert message={missing && removed.length === 0 ? t("operations.keys.takeOver.chooseOne") : null} />
        <ShareFields shares={shares} onChange={setShares} />
        <ConfirmSubmit
          open={asking}
          onClose={() => setAsking(false)}
          title={t("operations.keys.takeOver.confirmTitle")}
          body={t("operations.keys.takeOver.confirmBody", { devices: removed.map(nameOf).join("; ") })}
          confirmLabel={t("operations.keys.takeOver.button")}
          onConfirm={task.start}
          disabled={task.pending}
        >
          {t("operations.keys.takeOver.button")}
        </ConfirmSubmit>
      </TaskForm>
      <Outcome {...task} />
    </Disclosure>
  );
}

function RotateTask({ tenderId, onUpdated, pcs }: TaskProps & { pcs: ListedPc[] }) {
  const { t } = useTranslation();
  const api = useApi();
  const nameOf = usePcName(pcs);
  const [chosen, setChosen] = useState<string[]>([]);
  const [asking, setAsking] = useState(false);
  // The core shuts out only a PC that the directory already lists as no longer used.
  const unused = pcs.filter((pc) => pc.status !== "active");
  const task = useTask(
    () => api.rotateKey({ tenderId, removed: chosen }),
    () => {
      setChosen([]);
      onUpdated();
      return t("operations.keys.done");
    },
  );
  return (
    <Disclosure title={t("operations.keys.rotate.title")}>
      <When>{t("operations.keys.rotate.when")}</When>
      <TaskForm onSubmit={() => setAsking(true)}>
        {unused.length > 0 ? (
          <PcChecklist
            legend={t("operations.keys.rotate.removedLabel")}
            pcs={unused}
            chosen={chosen}
            onChange={setChosen}
          />
        ) : (
          <p className="max-w-[var(--prose-measure)] text-sm">{t("operations.keys.rotate.none")}</p>
        )}
        <ConfirmSubmit
          open={asking}
          onClose={() => setAsking(false)}
          title={t("operations.keys.rotate.confirmTitle")}
          body={
            chosen.length > 0
              ? t("operations.keys.rotate.confirmBody", { devices: chosen.map(nameOf).join("; ") })
              : t("operations.keys.rotate.confirmNone")
          }
          confirmLabel={t("operations.keys.rotate.button")}
          onConfirm={task.start}
          disabled={task.pending}
        >
          {t("operations.keys.rotate.button")}
        </ConfirmSubmit>
      </TaskForm>
      <Outcome {...task} />
    </Disclosure>
  );
}

function DeliverTask({ tenderId, onUpdated }: TaskProps) {
  const { t } = useTranslation();
  const api = useApi();
  const task = useTask(
    () => api.deliverKeys({ tenderId }),
    () => {
      onUpdated();
      return t("operations.keys.deliver.done");
    },
  );
  return (
    <Disclosure title={t("operations.keys.deliver.title")}>
      <When>{t("operations.keys.deliver.when")}</When>
      <Button onClick={task.start} disabled={task.pending}>
        {t("operations.keys.deliver.button")}
      </Button>
      <Outcome {...task} />
    </Disclosure>
  );
}

function HandOverTask({ tenderId, onUpdated }: TaskProps) {
  const { t } = useTranslation();
  const api = useApi();
  const [file, setFile] = useState<File | null>(null);
  const [code, setCode] = useState("");
  const [asking, setAsking] = useState(false);
  const task = useTask(
    async () => {
      if (file === null) throw new Error("no directory");
      return api.handOver({ tenderId, newDirectory: await file.arrayBuffer(), newCode: code.trim() });
    },
    () => {
      setCode("");
      onUpdated();
      return t("operations.keys.done");
    },
  );
  return (
    <Disclosure title={t("operations.keys.handOver.title")}>
      <When>{t("operations.keys.handOver.when")}</When>
      <TaskForm onSubmit={() => setAsking(true)}>
        <Field label={t("operations.keys.handOver.fileLabel")}>
          <FileInput required onChange={(event) => setFile(event.target.files?.[0] ?? null)} />
        </Field>
        <Field label={t("operations.keys.handOver.codeLabel")} hint={t("operations.keys.handOver.codeHint")}>
          <CodeInput required value={code} onChange={(event) => setCode(event.target.value)} />
        </Field>
        <ConfirmSubmit
          open={asking}
          onClose={() => setAsking(false)}
          title={t("operations.keys.handOver.confirmTitle")}
          body={t("operations.keys.handOver.confirmBody")}
          confirmLabel={t("operations.keys.handOver.button")}
          onConfirm={task.start}
          disabled={task.pending}
        >
          {t("operations.keys.handOver.button")}
        </ConfirmSubmit>
      </TaskForm>
      <Outcome {...task} />
    </Disclosure>
  );
}

/** The core gives these before it changes anything. After any other error the new kit can be in force already. */
const SHEETS_REFUSED: ReadonlySet<string> = new Set(["code_mismatch", "code_mistyped", "not_found"]);

/** The old kit stays in force until two sheets of the new one are typed back from paper (ADR-0085). */
function RecoveryKitTask({ onUpdated }: { onUpdated: () => void }) {
  const { t } = useTranslation();
  const api = useApi();
  const [step, setStep] = useState<"old" | "kit" | "prove">("old");
  const [shares, setShares] = useState(NO_SHARES);
  const [kit, setKit] = useState<RecoveryKit | null>(null);
  const [maybeInForce, setMaybeInForce] = useState(false);
  const top = useStepFocus(step);
  const startAgain = () => {
    setMaybeInForce(false);
    setShares(NO_SHARES);
    setKit(null);
    setStep("old");
  };
  const make = useTask(
    () => api.nextRecoveryKit(typed(shares)),
    (next) => {
      setShares(NO_SHARES);
      setKit(next);
      setStep("kit");
      return null;
    },
  );
  const change = useTask(
    () =>
      api.changeRecoveryKit(typed(shares)).catch((error: unknown) => {
        const nothingChanged = error instanceof CoreRefusal && SHEETS_REFUSED.has(error.code);
        if (!nothingChanged) setMaybeInForce(true);
        throw error;
      }),
    ({ code, every_tender }) => {
      startAgain();
      onUpdated();
      return every_tender
        ? t("operations.keys.kit.done", { code })
        : bad(t("operations.keys.kit.doneUnfinished", { code }));
    },
    (code) => {
      if (code === "code_mismatch") return t("enrol.start.mismatch");
      if (code !== "not_found") return null;
      // An earlier try may have put the new kit in force. Then these can be two sheets of the old one.
      if (maybeInForce) return t("operations.keys.kit.notInUse");
      startAgain();
      return t("operations.keys.kit.forgotten");
    },
  );
  const rewrite = useTask(
    () => api.rewriteRecoveryGrants(),
    ({ code, every_tender }) => {
      onUpdated();
      return every_tender
        ? t("operations.keys.kit.rewritten", { code })
        : bad(t("operations.keys.kit.notRewritten", { code }));
    },
  );
  // Each act says which sheets to keep, so what an earlier one said must not stand beside it.
  const only = (act: { start: () => void }) => () => {
    for (const task of [make, change, rewrite]) task.clear();
    act.start();
  };
  return (
    <Disclosure title={t("operations.keys.kit.title")}>
      <div ref={top} tabIndex={-1} className="flex flex-col gap-3 focus:outline-none">
        {step === "old" && (
          <>
            <When>{t("operations.keys.kit.when")}</When>
            <TaskForm onSubmit={only(make)}>
              <ShareFields shares={shares} onChange={setShares} />
              <Button type="submit" disabled={make.pending || rewrite.pending}>
                {t("operations.keys.kit.button")}
              </Button>
            </TaskForm>
            <Outcome {...make} />
          </>
        )}
        {step === "kit" && kit !== null && (
          <>
            <When>{t("operations.keys.kit.kitBody")}</When>
            <RecoverySheets kit={kit} />
            <div className="flex flex-wrap gap-3">
              <Button onClick={() => setStep("prove")}>{t("operations.keys.kit.kitDone")}</Button>
              {!maybeInForce && <Button onClick={startAgain}>{t("operations.keys.kit.keepOld")}</Button>}
            </div>
          </>
        )}
        {step === "prove" && (
          <>
            <When>{t("operations.keys.kit.proveBody")}</When>
            <TaskForm onSubmit={only(change)}>
              <ShareFields shares={shares} onChange={setShares} />
              <div className="flex flex-wrap gap-3">
                <Button type="submit" disabled={change.pending}>
                  {t("operations.keys.kit.proveSubmit")}
                </Button>
                <Button
                  disabled={change.pending}
                  onClick={() => {
                    change.clear();
                    setStep("kit");
                  }}
                >
                  {t("enrol.start.backToKit")}
                </Button>
              </div>
            </TaskForm>
          </>
        )}
        <Outcome {...change} />
        {maybeInForce && <When>{t("operations.keys.kit.maybeInForce")}</When>}
      </div>
      {step === "old" && (
        <>
          <When>{t("operations.keys.kit.rewriteWhen")}</When>
          <Button onClick={only(rewrite)} disabled={rewrite.pending || make.pending}>
            {t("operations.keys.kit.rewrite")}
          </Button>
          <Outcome {...rewrite} />
        </>
      )}
    </Disclosure>
  );
}

function ReanchorTask({ tenderId, onUpdated }: TaskProps) {
  const { t } = useTranslation();
  const api = useApi();
  const [shares, setShares] = useState(NO_SHARES);
  const task = useTask(
    () => api.reanchor({ tenderId, ...typed(shares) }),
    () => {
      setShares(NO_SHARES);
      onUpdated();
      return t("operations.keys.done");
    },
  );
  return (
    <Disclosure title={t("operations.keys.reanchor.title")}>
      <When>{t("operations.keys.reanchor.when")}</When>
      <TaskForm onSubmit={task.start}>
        <ShareFields shares={shares} onChange={setShares} />
        <Button type="submit" disabled={task.pending}>
          {t("operations.keys.reanchor.button")}
        </Button>
      </TaskForm>
      <Outcome {...task} />
    </Disclosure>
  );
}

function DeleteTask({ tenderId, onUpdated, tender }: TaskProps & { tender: Tender }) {
  const { t } = useTranslation();
  const api = useApi();
  const [shares, setShares] = useState(NO_SHARES);
  const [asking, setAsking] = useState(false);
  const task = useTask(
    () => api.requestEarlyShred({ tenderId, ...typed(shares) }),
    () => {
      setShares(NO_SHARES);
      onUpdated();
      return t("operations.keys.shred.done");
    },
  );
  return (
    <Disclosure title={t("operations.keys.shred.title")}>
      <When>{t("operations.keys.shred.when")}</When>
      {tender.status === "closed" ? (
        <TaskForm onSubmit={() => setAsking(true)}>
          <ShareFields shares={shares} onChange={setShares} />
          <ConfirmSubmit
            open={asking}
            onClose={() => setAsking(false)}
            title={t("operations.keys.shred.confirmTitle", { tender: tender.title })}
            body={t("operations.keys.shred.confirmBody")}
            confirmLabel={t("operations.keys.shred.button")}
            onConfirm={task.start}
            disabled={task.pending}
          >
            {t("operations.keys.shred.button")}
          </ConfirmSubmit>
        </TaskForm>
      ) : (
        <p className="max-w-[var(--prose-measure)] text-sm">{t("operations.keys.shred.open")}</p>
      )}
      <Outcome {...task} />
    </Disclosure>
  );
}

/**
 * The rare acts on a tender's keys. Each stays closed and says when it is meant, because most of them
 * cannot be taken back and none is part of a day's work. Only an Authority PC does more than report a loss.
 */
export function KeysAndRecovery({
  tenderId,
  tender,
  onUpdated,
}: {
  tenderId: TenderId;
  tender: Tender;
  onUpdated: () => void;
}) {
  const { t } = useTranslation();
  const isAuthority = useSession().role === "authority";
  const pcs = useListedPcs();
  const task = { tenderId, onUpdated };
  return (
    <Panel title={t("operations.keys.title")} subtitle={t("operations.keys.subtitle")}>
      <div className="flex flex-col">
        {isAuthority && (
          <>
            <DeliverTask {...task} />
            <RotateTask {...task} pcs={pcs} />
          </>
        )}
        <LostPcTask tenderId={tenderId} pcs={pcs} />
        {isAuthority && (
          <>
            <RecoverKeysTask {...task} />
            <TakeOverTask {...task} pcs={pcs} />
            <HandOverTask {...task} />
            <RecoveryKitTask onUpdated={onUpdated} />
            <ReanchorTask {...task} />
            <DeleteTask {...task} tender={tender} />
          </>
        )}
      </div>
    </Panel>
  );
}
