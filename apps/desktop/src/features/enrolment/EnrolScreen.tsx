import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { type FormEvent, Suspense, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import { CodeSymbols, type ErrorCode } from "../../bindings/schema";
import { useApi } from "../../shared/core";
import { Button } from "../../shared/ui/button";
import { BlockedIcon } from "../../shared/ui/icons";

const MAX_DIRECTORY_BYTES = 64 * 1024;

const FIELD_IDS = { file: "enrol-directory", code: "enrol-code" } as const;
type Field = keyof typeof FIELD_IDS;

const REFUSALS = {
  directory_refused: "file",
  not_listed: "file",
  code_mistyped: "code",
  code_mismatch: null,
  already_pinned: null,
} as const satisfies Partial<Record<ErrorCode, Field | null>>;
type Refusal = keyof typeof REFUSALS;

const PROBLEMS = {
  ...REFUSALS,
  file_missing: "file",
  file_too_large: "file",
  code_missing: "code",
  failed: null,
} as const satisfies Record<string, Field | null>;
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

const PANEL = "flex flex-col gap-3 border border-rule-strong bg-sheet p-4";

function ThisPcKeys() {
  const { t } = useTranslation();
  const api = useApi();
  const { data } = useSuspenseQuery({ queryKey: ["this_pc"], queryFn: () => api.thisPc() });
  const [copied, setCopied] = useState<"copied" | "failed" | null>(null);
  const copy = () =>
    Promise.resolve()
      .then(() => navigator.clipboard.writeText(data.public_keys))
      .then(
        () => setCopied("copied"),
        () => setCopied("failed"),
      );
  return (
    <>
      <div className="flex flex-col gap-1">
        <label htmlFor="enrol-public-keys" className="font-semibold text-sm">
          {t("enrol.keys.label")}
        </label>
        <textarea
          id="enrol-public-keys"
          readOnly
          rows={5}
          value={data.public_keys}
          spellCheck={false}
          className="w-full resize-none rounded-sm border border-rule-strong bg-paper p-2 font-mono text-xs"
        />
      </div>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <Button onClick={copy}>{t("enrol.keys.copy")}</Button>
        {/* Always rendered, so a screen reader hears the result (WCAG 4.1.3). */}
        <p role="status" className="text-sm">
          {copied && t(`enrol.keys.${copied}`)}
        </p>
      </div>
      <dl className="flex flex-col gap-1">
        <dt className="font-semibold text-sm">{t("enrol.keys.code")}</dt>
        <dd className="font-mono text-lg tracking-wider">{data.fingerprint_code}</dd>
        <dd className="max-w-prose text-ink-2 text-sm">{t("enrol.keys.codeHelp")}</dd>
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
        // Focus the field without a hash navigation, which the router would load as a navigation.
        event.preventDefault();
        document.getElementById(id)?.focus();
      }}
      className="underline underline-offset-2"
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

  const fieldProblem = (field: Field) => problems.find((problem) => PROBLEMS[problem] === field);
  const describe = (field: Field) => {
    const problem = fieldProblem(field);
    const id = FIELD_IDS[field];
    return {
      id,
      "aria-describedby": problem ? `${id}-hint ${id}-error` : `${id}-hint`,
      "aria-invalid": problem !== undefined,
    };
  };
  const fieldError = (field: Field) => {
    const problem = fieldProblem(field);
    return (
      problem && (
        <p id={`${FIELD_IDS[field]}-error`} className="font-semibold text-nogo text-sm">
          {t(`enrol.problem.${problem}`)}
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
          className="flex flex-col gap-2 border-2 border-nogo bg-sheet p-4"
        >
          <h3 id="enrol-problem" className="flex items-center gap-2 font-semibold text-nogo">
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
        <label htmlFor={FIELD_IDS.file} className="font-semibold text-sm">
          {t("enrol.pin.file")}
        </label>
        <p id={`${FIELD_IDS.file}-hint`} className="text-ink-2 text-sm">
          {t("enrol.pin.fileHint")}
        </p>
        {fieldError("file")}
        <input
          type="file"
          {...describe("file")}
          onChange={(event) => setFile(event.target.files?.[0] ?? null)}
          className="self-start rounded-sm text-sm file:mr-3 file:min-h-8 file:rounded-sm file:border file:border-rule-strong file:border-solid file:bg-sheet file:px-3 file:text-ink hover:file:bg-paper aria-invalid:ring-2 aria-invalid:ring-nogo"
        />
      </div>
      <div className="flex flex-col gap-1">
        <label htmlFor={FIELD_IDS.code} className="font-semibold text-sm">
          {t("enrol.pin.code")}
        </label>
        <p id={`${FIELD_IDS.code}-hint`} className="max-w-prose text-ink-2 text-sm">
          {t("enrol.pin.codeHint")}
        </p>
        {fieldError("code")}
        <input
          type="text"
          {...describe("code")}
          value={code}
          onChange={(event) => setCode(event.target.value)}
          autoComplete="off"
          autoCapitalize="characters"
          autoCorrect="off"
          spellCheck={false}
          className="min-h-8 w-full max-w-md rounded-sm border border-rule-strong bg-sheet px-2 font-mono tracking-wider aria-invalid:border-2 aria-invalid:border-nogo"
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

export function EnrolScreen() {
  const { t } = useTranslation();
  return (
    <div className="mx-auto flex max-w-3xl flex-col gap-5">
      <header className="flex flex-col gap-2">
        <h1 className="font-semibold text-2xl leading-tight">{t("enrol.title")}</h1>
        <p className="max-w-prose text-sm">{t("enrol.intro")}</p>
      </header>
      <section aria-labelledby="enrol-keys" className={PANEL}>
        <h2 id="enrol-keys" className="font-semibold text-lg">
          {t("enrol.keys.title")}
        </h2>
        <p className="max-w-prose text-sm">{t("enrol.keys.body")}</p>
        <Suspense fallback={null}>
          <ThisPcKeys />
        </Suspense>
      </section>
      <section aria-labelledby="enrol-pin" className={PANEL}>
        <h2 id="enrol-pin" className="font-semibold text-lg">
          {t("enrol.pin.title")}
        </h2>
        <p className="max-w-prose text-sm">{t("enrol.pin.body")}</p>
        <PinForm />
      </section>
    </div>
  );
}
