import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { type FormEvent, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import type { RecoveryKit } from "../../bindings/schema";
import { useApi } from "../../shared/core";
import { Button } from "../../shared/ui/button";
import { CodeInput, Field, TextInput } from "../../shared/ui/field";
import { InlineAlert } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";
import { RecoverySheets } from "../../shared/ui/recovery-sheets";
import { useStepFocus } from "../../shared/ui/steps";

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
  const [kit, setKit] = useState<RecoveryKit | null>(null);
  const [first, setFirst] = useState("");
  const [second, setSecond] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const errorId = useId();
  const refusedBy = problem === null ? undefined : errorId;
  const top = useStepFocus(step);
  const go = (next: Step) => {
    setProblem(null);
    setStep(next);
  };

  const makeKit = useMutation({
    mutationFn: () => api.firstRecoveryKit(),
    onSuccess: (made) => {
      setKit(made);
      go("kit");
    },
    onError: () => setProblem(t("enrol.start.failed")),
  });
  const start = useMutation({
    mutationFn: () =>
      api.startOrganisation({ person: person.trim(), firstShare: first.trim(), secondShare: second.trim() }),
    onSuccess: () => {
      setKit(null);
      queryClient.removeQueries({ queryKey: ["session"] });
      return navigate({ to: "/" });
    },
    onError: (error) => {
      const refused = error instanceof CoreRefusal ? error.code : null;
      if (refused === "code_mistyped") setProblem(t("enrol.start.mistyped"));
      else if (refused === "code_mismatch") setProblem(t("enrol.start.mismatch"));
      else if (refused === "not_found") {
        setKit(null);
        setStep("name");
        setProblem(t("enrol.start.forgotten"));
      } else setProblem(t("enrol.start.failed"));
    },
  });

  const submitName = (event: FormEvent) => {
    event.preventDefault();
    if (person.trim() === "") setProblem(t("enrol.start.nameMissing"));
    else if (kit !== null) go("kit");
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
      {step === "kit" && kit !== null && (
        <Panel title={t("enrol.start.kitTitle")}>
          <p className="max-w-[var(--prose-measure)] text-sm">{t("enrol.start.kitBody")}</p>
          <RecoverySheets kit={kit} />
          <div className="flex flex-wrap gap-3">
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
