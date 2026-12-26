import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { type FormEvent, Suspense, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import { CodeSymbols, type ErrorCode } from "../../bindings/schema";
import { useArrival } from "../../shared/arrival";
import { copyText } from "../../shared/clipboard";
import { useApi } from "../../shared/core";
import { Button } from "../../shared/ui/button";
import { CodeInput, Field, FileInput, LABEL_TEXT_CLASS, TextArea, TextInput } from "../../shared/ui/field";
import { BlockedIcon } from "../../shared/ui/icons";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";
import { StartOrganisation } from "./StartOrganisation";

const MAX_DIRECTORY_BYTES = 64 * 1024;

const FIELD_IDS = { file: "enrol-directory", code: "enrol-code" } as const;
type FieldName = keyof typeof FIELD_IDS;

const REFUSALS = {
  directory_refused: "file",
  not_listed: "file",
  code_mistyped: "code",
  code_mismatch: null,
  already_pinned: null,
} as const satisfies Partial<Record<ErrorCode, FieldName | null>>;
type Refusal = keyof typeof REFUSALS;

const PROBLEMS = {
  ...REFUSALS,
  file_missing: "file",
  file_too_large: "file",
  code_missing: "code",
  failed: null,
} as const satisfies Record<string, FieldName | null>;
type Problem = keyof typeof PROBLEMS;

const isRefusal = (code: ErrorCode): code is Refusal => Object.hasOwn(REFUSALS, code);

function refusal(error: Error): Problem {
  return error instanceof CoreRefusal && isRefusal(error.code) ? error.code : "failed";
}

function problemsBeforeSending(file: File | null, code: string, codeParses: boolean): Problem[] {
  const fileProblem: Problem | null =
    file === null ? "file_missing" : file.size > MAX_DIRECTORY_BYTES ? "file_too_large" : null;
  const codeProblem: Problem | null = code.trim() === "" ? "code_missing" : codeParses ? null : "code_mistyped";
  return [fileProblem, codeProblem].filter((problem) => problem !== null);
}

function ThisPcKeys() {
  const { t } = useTranslation();
  const api = useApi();
  const { data } = useSuspenseQuery({ queryKey: ["this_pc"], queryFn: () => api.thisPc() });
  const [copied, setCopied] = useState<"copied" | "failed" | null>(null);
  const copy = () =>
    copyText(data.public_keys).then(
      () => setCopied("copied"),
      () => setCopied("failed"),
    );
  return (
    <>
      <div className="flex flex-col gap-1">
        <label htmlFor="enrol-public-keys" className={LABEL_TEXT_CLASS}>
          {t("enrol.keys.label")}
        </label>
        <TextArea
          id="enrol-public-keys"
          readOnly
          rows={5}
          value={data.public_keys}
          spellCheck={false}
          className="w-full resize-none font-mono text-xs"
        />
      </div>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <Button onClick={copy}>{t("enrol.keys.copy")}</Button>
        <p role="status" className="text-sm">
          {copied && t(`enrol.keys.${copied}`)}
        </p>
      </div>
      <dl className="flex flex-col gap-1">
        <dt className={LABEL_TEXT_CLASS}>{t("enrol.keys.code")}</dt>
        <dd className="font-mono text-lg tracking-wider">{data.fingerprint_code}</dd>
        <dd className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("enrol.keys.codeHelp")}</dd>
      </dl>
    </>
  );
}

function ProblemLine({ problem }: { problem: Problem }) {
  const { t } = useTranslation();
  const field = PROBLEMS[problem];
  const text = t(`enrol.problem.${problem}`);
  if (field === null) return text;
  const id = FIELD_IDS[field];
  return (
    <a
      href={`#${id}`}
      onClick={(event) => {
        event.preventDefault();
        document.getElementById(id)?.focus();
      }}
      className="inline-flex min-h-8 items-center underline underline-offset-2"
    >
      {text}
    </a>
  );
}

function PinForm() {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const [file, setFile] = useState<File | null>(null);
  const [code, setCode] = useState("");
  const [problems, setProblems] = useState<Problem[]>([]);
  const summary = useRef<HTMLElement>(null);
  useEffect(() => {
    if (problems.length > 0) summary.current?.focus();
  }, [problems]);
  const pin = useMutation({
    mutationFn: api.pinAuthority,
    onSuccess: () => {
      queryClient.removeQueries({ queryKey: ["session"] });
      return navigate({ to: "/" });
    },
    onError: (error) => setProblems([refusal(error)]),
  });

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const symbols = CodeSymbols.safeParse(code);
    const found = problemsBeforeSending(file, code, symbols.success);
    setProblems(found);
    if (found.length === 0 && file !== null && symbols.success)
      pin.mutate({ directory: await file.arrayBuffer(), fingerprintCode: symbols.data });
  };

  const fieldProblem = (field: FieldName) => problems.find((problem) => PROBLEMS[problem] === field);
  const describe = (field: FieldName) => {
    const problem = fieldProblem(field);
    const id = FIELD_IDS[field];
    return {
      id,
      "aria-describedby": problem ? `${id}-hint ${id}-error` : `${id}-hint`,
      "aria-invalid": problem !== undefined,
    };
  };
  const fieldError = (field: FieldName) => {
    const problem = fieldProblem(field);
    return (
      problem && (
        <p
          id={`${FIELD_IDS[field]}-error`}
          className="inline-flex items-center gap-1.5 font-semibold text-nogo text-sm"
        >
          <BlockedIcon />
          <span>{t(`enrol.problem.${problem}`)}</span>
        </p>
      )
    );
  };

  return (
    <form noValidate onSubmit={submit} className="flex flex-col gap-4">
      {problems.length > 0 && (
        <section
          ref={summary}
          tabIndex={-1}
          aria-labelledby="enrol-problem"
          className="flex flex-col gap-2 border-2 border-nogo bg-nogo-wash p-4"
        >
          <h3 id="enrol-problem" className="flex items-center gap-2 font-semibold text-nogo text-sm">
            <BlockedIcon />
            {t("enrol.problem.title")}
          </h3>
          <ul className="flex flex-col gap-1 text-sm">
            {problems.map((problem) => (
              <li key={problem}>
                <ProblemLine problem={problem} />
              </li>
            ))}
          </ul>
        </section>
      )}
      <div className="flex flex-col gap-1">
        <label htmlFor={FIELD_IDS.file} className={LABEL_TEXT_CLASS}>
          {t("enrol.pin.file")}
        </label>
        <p id={`${FIELD_IDS.file}-hint`} className="max-w-[var(--prose-measure)] text-ink-2 text-sm">
          {t("enrol.pin.fileHint")}
        </p>
        {fieldError("file")}
        <FileInput {...describe("file")} onChange={(event) => setFile(event.target.files?.[0] ?? null)} />
      </div>
      <div className="flex flex-col gap-1">
        <label htmlFor={FIELD_IDS.code} className={LABEL_TEXT_CLASS}>
          {t("enrol.pin.code")}
        </label>
        <p id={`${FIELD_IDS.code}-hint`} className="max-w-[var(--prose-measure)] text-ink-2 text-sm">
          {t("enrol.pin.codeHint")}
        </p>
        {fieldError("code")}
        <TextInput
          type="text"
          {...describe("code")}
          value={code}
          onChange={(event) => setCode(event.target.value)}
          autoComplete="off"
          autoCapitalize="characters"
          autoCorrect="off"
          spellCheck={false}
          className="w-full max-w-md font-mono tracking-wider"
        />
      </div>
      <div>
        <Button type="submit" disabled={pin.isPending}>
          {t("enrol.pin.submit")}
        </Button>
      </div>
    </form>
  );
}

const PATHS = ["join", "start", "replace"] as const;

export function EnrolScreen() {
  const { t } = useTranslation();
  const [path, setPath] = useState<(typeof PATHS)[number]>("join");
  const choiceId = useId();
  useArrival(t("enrol.title"));
  return (
    <div className="mx-auto flex max-w-3xl flex-col gap-[var(--screen-gap)]">
      <header className="flex flex-col gap-2 print:hidden">
        <h1 className="font-semibold text-2xl leading-tight">{t("enrol.title")}</h1>
        <p id={choiceId} className="max-w-[var(--prose-measure)] text-sm">
          {t("enrol.choice.question")}
        </p>
        {/* biome-ignore lint/a11y/useSemanticElements: a fieldset would announce these buttons as form fields. */}
        <div role="group" aria-labelledby={choiceId} className="flex flex-wrap gap-2">
          {PATHS.map((option) => (
            <Button key={option} aria-pressed={path === option} onClick={() => setPath(option)}>
              {t(`enrol.choice.${option}`)}
            </Button>
          ))}
        </div>
      </header>
      {path === "join" && <JoinOrganisation />}
      {path === "start" && <StartOrganisation />}
      {path === "replace" && (
        <Panel title={t("enrol.replace.title")}>
          <p className="max-w-[var(--prose-measure)] text-sm">{t("enrol.replace.body")}</p>
          <LicenceInstall />
          <ReplaceForm />
        </Panel>
      )}
    </div>
  );
}

function JoinOrganisation() {
  const { t } = useTranslation();
  return (
    <>
      <p className="max-w-[var(--prose-measure)] text-sm">{t("enrol.intro")}</p>
      <Panel title={t("enrol.keys.title")}>
        <p className="max-w-[var(--prose-measure)] text-sm">{t("enrol.keys.body")}</p>
        <Suspense fallback={null}>
          <ThisPcKeys />
        </Suspense>
      </Panel>
      <Panel title={t("enrol.pin.title")}>
        <p className="max-w-[var(--prose-measure)] text-sm">{t("enrol.pin.body")}</p>
        <PinForm />
      </Panel>
    </>
  );
}

function LicenceInstall() {
  const { t } = useTranslation();
  const api = useApi();
  const [notice, setNotice] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  return (
    <div className="flex flex-col gap-2">
      <Button
        type="button"
        onClick={() => {
          void api
            .installLicenceFile()
            .then((next) => {
              setProblem(null);
              if (next) setNotice(next);
            })
            .catch(() => {
              setNotice(null);
              setProblem(t("enrol.replace.failed"));
            });
        }}
      >
        {t("operations.gaps.licenceButton")}
      </Button>
      <StatusRegion message={notice} />
      <InlineAlert message={problem} />
    </div>
  );
}

function ReplaceForm() {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const [file, setFile] = useState<File | null>(null);
  const [code, setCode] = useState("");
  const [first, setFirst] = useState("");
  const [second, setSecond] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const problemId = useId();
  // The core refuses the four values as one, so the message belongs to each of them.
  const refusedBy = problem === null ? undefined : problemId;
  const replace = useMutation({
    mutationFn: api.replaceAuthorityPc,
    onSuccess: () => {
      queryClient.removeQueries({ queryKey: ["session"] });
      return navigate({ to: "/" });
    },
    onError: () => setProblem(t("enrol.replace.failed")),
  });
  return (
    <form
      className="flex flex-col gap-3"
      onSubmit={(event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        if (file === null || code.trim() === "" || first.trim() === "" || second.trim() === "") {
          setProblem(t("enrol.replace.failed"));
          return;
        }
        void file.arrayBuffer().then((oldDirectory) =>
          replace.mutate({
            oldDirectory,
            oldCode: code.trim(),
            firstShare: first.trim(),
            secondShare: second.trim(),
          }),
        );
      }}
    >
      <Field label={t("enrol.replace.file")} refusedBy={refusedBy}>
        <FileInput onChange={(event) => setFile(event.target.files?.[0] ?? null)} />
      </Field>
      <Field label={t("enrol.replace.code")} refusedBy={refusedBy}>
        <CodeInput value={code} onChange={(event) => setCode(event.target.value)} />
      </Field>
      <Field label={t("enrol.replace.first")} refusedBy={refusedBy}>
        <CodeInput value={first} onChange={(event) => setFirst(event.target.value)} />
      </Field>
      <Field label={t("enrol.replace.second")} refusedBy={refusedBy}>
        <CodeInput value={second} onChange={(event) => setSecond(event.target.value)} />
      </Field>
      <Button type="submit" disabled={replace.isPending}>
        {t("enrol.replace.submit")}
      </Button>
      <InlineAlert id={problemId} message={problem} />
    </form>
  );
}
