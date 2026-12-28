import { skipToken, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal, isDenied } from "../../bindings/api";
import type { DocId, IngestResult, TenderId } from "../../bindings/schema";
import { useApi } from "../../shared/core";
import { formatCount, type Language } from "../../shared/i18n/format";
import { Button } from "../../shared/ui/button";
import { CheckboxField } from "../../shared/ui/field";
import { BlockedIcon, GoIcon } from "../../shared/ui/icons";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";

/** What became of one chosen file. */
type Outcome = { fileNo: number; fileName: string } & (
  | { read: IngestResult; asAddendum: boolean }
  | { problem: (typeof PROBLEMS)[number] | "failed" }
);

/** The files of the last choice. It lives in the query cache, so it survives a visit to another screen. */
interface Reading {
  /** The choice at work, from the open dialog to its last file. The lock empties the cache, and that ends it too. */
  run: symbol | null;
  now: { n: number; total: number; fileName: string } | null;
  outcomes: Outcome[];
  dialogFailed: boolean;
}

const NOTHING: Reading = { run: null, now: null, outcomes: [], dialogFailed: false };
const PROBLEMS = ["already_added", "file_not_opened", "file_type_not_read", "refused"] as const;

/** "Addendum 2" stands before "Addendum 10". */
const BY_NAME = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });

const problemOf = (error: unknown) =>
  PROBLEMS.find((problem) => error instanceof CoreRefusal && error.code === problem) ?? "failed";

function OutcomeLine({ outcome, lng }: { outcome: Outcome; lng: Language }) {
  const { t } = useTranslation();
  if (!("read" in outcome)) {
    return (
      <li className="flex items-start gap-2 border-rule border-b py-2 font-medium text-nogo last:border-b-0">
        <BlockedIcon />
        <span className="min-w-0 break-words">
          {t(`operations.intake.problem.${outcome.problem}`, { fileName: outcome.fileName })}
        </span>
      </li>
    );
  }
  const { read, asAddendum, fileName } = outcome;
  return (
    <li className="flex items-start gap-2 border-rule border-b py-2 last:border-b-0">
      <span className="text-go">
        <GoIcon />
      </span>
      <span className="min-w-0 break-words">
        {t(asAddendum ? "operations.intake.addendumRead" : "operations.intake.ingestedNotice", {
          fileName,
          added: formatCount(read.requirements_added, lng),
          superseded: formatCount(read.superseded_count, lng),
        })}
        {read.pages_unreadable > 0 && (
          <strong className="block font-medium text-nogo">
            {t("operations.intake.unreadable", {
              count: read.pages_unreadable,
              n: formatCount(read.pages_unreadable, lng),
            })}
          </strong>
        )}
      </span>
    </li>
  );
}

/** Takes the tender's documents, one or more at a time, and says for each what became of it (FR-01, FR-06). */
export function TenderFilesPanel({
  tenderId,
  mainDocId,
  lng,
  onUpdated,
}: {
  tenderId: TenderId;
  mainDocId: DocId | null;
  lng: Language;
  onUpdated: () => Promise<unknown>;
}) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const hintId = useId();
  const [ticked, setTicked] = useState(false);
  const amends = ticked ? mainDocId : null;

  const key = ["tender-files", tenderId];
  const { data: reading = NOTHING } = useQuery<Reading>({ queryKey: key, queryFn: skipToken, gcTime: Infinity });
  const load = () => queryClient.getQueryData<Reading>(key) ?? NOTHING;

  const read = useMutation({
    mutationFn: async (amended: DocId | null) => {
      const run = Symbol("one choice of files");
      const isAtWork = () => load().run === run;
      const show = (next: Partial<Reading>) => {
        if (isAtWork()) queryClient.setQueryData<Reading>(key, { ...load(), ...next });
      };
      // Before the dialog opens, so nobody opens a second one beside it.
      queryClient.setQueryData<Reading>(key, { ...load(), run, dialogFailed: false });
      try {
        const chosen = await api.chooseTenderFiles().catch((error: unknown) => {
          show({ dialogFailed: true });
          throw error;
        });
        if (chosen.length === 0) return;
        // A later addendum can replace a clause of an earlier one, so the order counts.
        const files = chosen.toSorted((a, b) => BY_NAME.compare(a.file_name, b.file_name));
        show({ outcomes: [] });
        for (const [index, { file_no: fileNo, file_name: fileName }] of files.entries()) {
          if (!isAtWork()) break;
          show({ now: { n: index + 1, total: files.length, fileName } });
          const outcome: Outcome = await api.ingestTenderFile({ tenderId, fileNo, amends: amended }).then(
            (result) => ({ fileNo, fileName, read: result, asAddendum: amended !== null }),
            (error: unknown) => {
              const failed: Outcome = { fileNo, fileName, problem: problemOf(error) };
              // The core has let go of the other files of this choice.
              if (isDenied(error)) {
                show({ outcomes: [...load().outcomes, failed] });
                throw error;
              }
              return failed;
            },
          );
          show({ outcomes: [...load().outcomes, outcome] });
        }
        // Once, after the last file: what the screens ask for counts as activity of the person, and would hold the
        // PC open while nobody is there (ADR-0068).
        if (isAtWork()) void onUpdated();
      } finally {
        show({ run: null, now: null });
      }
    },
  });
  const { run, now, outcomes, dialogFailed } = reading;
  const busy = run !== null;

  return (
    <Panel title={t("operations.intake.title")}>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          if (!busy) read.mutate(amends);
        }}
        className="flex flex-col gap-3"
      >
        <div>
          <CheckboxField
            label={t("operations.intake.addendumToggle")}
            describedBy={hintId}
            checked={amends !== null}
            disabled={mainDocId === null || busy}
            onChange={setTicked}
          />
          <p id={hintId} className="max-w-[var(--prose-measure)] text-ink-2 text-xs">
            {t(mainDocId === null ? "operations.intake.addendumNeedsMain" : "operations.intake.addendumHint")}
          </p>
        </div>
        <div>
          <Button type="submit" disabled={busy}>
            {t("operations.intake.submitButton")}
          </Button>
        </div>
        <StatusRegion
          message={
            now &&
            t("operations.intake.reading", {
              fileName: now.fileName,
              n: formatCount(now.n, lng),
              total: formatCount(now.total, lng),
            })
          }
        />
        <div aria-live="polite">
          {outcomes.length > 0 && (
            <ul aria-label={t("operations.intake.outcomes")} className="max-w-[var(--prose-measure)] text-ink text-sm">
              {outcomes.map((outcome) => (
                <OutcomeLine key={outcome.fileNo} outcome={outcome} lng={lng} />
              ))}
            </ul>
          )}
        </div>
        <InlineAlert message={dialogFailed ? t("operations.intake.dialogFailed") : null} />
      </form>
    </Panel>
  );
}
