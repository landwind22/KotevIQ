import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { type FormEvent, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import { useApi } from "../../shared/core";
import { Button } from "../../shared/ui/button";
import { CodeInput, Field, TextInput } from "../../shared/ui/field";
import { InlineAlert } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";

type Step = "name" | "kit" | "prove";

/**
 * Makes this PC the Authority of a new organisation (UC-13, ADR-0060). The kit is shown before
 * anything is signed, and two sheets are typed back from paper, because it can never be shown again.
 */
export function StartOrganisation() {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const [step, setStep] = useState<Step>("name");
  const [person, setPerson] = useState("");
  const [kit, setKit] = useState<string[]>([]);
  const [first, setFirst] = useState("");
  const [second, setSecond] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const errorId = useId();
  const refusedBy = problem === null ? undefined : errorId;
  const top = useRef<HTMLDivElement>(null);
  const shown = useRef(step);
  useEffect(() => {
    if (shown.current === step) return;
    shown.current = step;
    top.current?.focus();
  }, [step]);
  const go = (next: Step) => {
    setProblem(null);
    setStep(next);
  };

  const makeKit = useMutation({
    mutationFn: () => api.firstRecoveryKit(),
    onSuccess: ({ shares }) => {
      setKit(shares);
      go("kit");
    },
    onError: () => setProblem(t("enrol.start.failed")),
  });
  const start = useMutation({
    mutationFn: () =>
      api.startOrganisation({ person: person.trim(), firstShare: first.trim(), secondShare: second.trim() }),
    onSuccess: () => {
      setKit([]);
      queryClient.removeQueries({ queryKey: ["session"] });
      return navigate({ to: "/" });
    },
    onError: (error) => {
      const refused = error instanceof CoreRefusal ? error.code : null;
      if (refused === "code_mistyped") setProblem(t("enrol.start.mistyped"));
      else if (refused === "code_mismatch") setProblem(t("enrol.start.mismatch"));
      else if (refused === "not_found") {
        setKit([]);
        setStep("name");
        setProblem(t("enrol.start.forgotten"));
      } else setProblem(t("enrol.start.failed"));
    },
  });

  const submitName = (event: FormEvent) => {
    event.preventDefault();
    if (person.trim() === "") setProblem(t("enrol.start.nameMissing"));
    else if (kit.length > 0) go("kit");
    else makeKit.mutate();
  };
  const submitProof = (event: FormEvent) => {
    event.preventDefault();
    if (first.trim() === "" || second.trim() === "") setProblem(t("enrol.start.sharesMissing"));
    else start.mutate();
  };

  return (
    <div ref={top} tabIndex={-1} className="focus:outline-none">
      {step === "name" && (
        <Panel title={t("enrol.start.nameTitle")}>
          <p className="max-w-[var(--prose-measure)] text-sm">{t("enrol.start.nameBody")}</p>
          <form noValidate onSubmit={submitName} className="flex flex-col gap-3">
            <Field label={t("enrol.start.nameLabel")} refusedBy={refusedBy}>
              <TextInput
                autoComplete="name"
                maxLength={160}
                value={person}
                onChange={(event) => setPerson(event.target.value)}
                className="w-full max-w-md"
              />
            </Field>
            <div>
              <Button type="submit" disabled={makeKit.isPending}>
                {t("enrol.start.nameSubmit")}
              </Button>
            </div>
            <InlineAlert id={errorId} message={problem} />
          </form>
        </Panel>
      )}
      {step === "kit" && (
        <Panel title={t("enrol.start.kitTitle")}>
          <p className="max-w-[var(--prose-measure)] text-sm print:hidden">{t("enrol.start.kitBody")}</p>
          <ol className="flex flex-col gap-3">
            {kit.map((share, index) => (
              <li
                key={share}
                className="flex flex-col gap-1 border border-rule-strong bg-paper p-3 print:break-after-page print:border-0 print:last:break-after-auto"
              >
                <h3 className="font-semibold text-sm">{t("enrol.start.sheet", { n: index + 1 })}</h3>
                <p className="wrap-anywhere font-mono text-lg tracking-wider">{share}</p>
                <p className="text-ink-2 text-sm">{t("enrol.start.sheetUse")}</p>
              </li>
            ))}
          </ol>
          <div className="flex flex-wrap gap-3 print:hidden">
            <Button onClick={() => window.print()}>{t("enrol.start.print")}</Button>
            <Button onClick={() => go("prove")}>{t("enrol.start.kitDone")}</Button>
            <Button onClick={() => go("name")}>{t("enrol.start.back")}</Button>
          </div>
        </Panel>
      )}
      {step === "prove" && (
        <Panel title={t("enrol.start.proveTitle")}>
          <p className="max-w-[var(--prose-measure)] text-sm">{t("enrol.start.proveBody")}</p>
          <form noValidate onSubmit={submitProof} className="flex flex-col gap-3">
            <Field label={t("enrol.start.firstShare")} refusedBy={refusedBy}>
              <CodeInput value={first} onChange={(event) => setFirst(event.target.value)} className="w-full" />
            </Field>
            <Field label={t("enrol.start.secondShare")} refusedBy={refusedBy}>
              <CodeInput value={second} onChange={(event) => setSecond(event.target.value)} className="w-full" />
            </Field>
            <div className="flex flex-wrap gap-3">
              <Button type="submit" disabled={start.isPending}>
                {t("enrol.start.proveSubmit")}
              </Button>
              <Button onClick={() => go("kit")}>{t("enrol.start.backToKit")}</Button>
            </div>
            <InlineAlert id={errorId} message={problem} />
          </form>
        </Panel>
      )}
    </div>
  );
}
