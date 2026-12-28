import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useRef } from "react";
import { useTranslation } from "react-i18next";
import type { OwnInsertion, SectionWorkspace, TenderId } from "../../bindings/schema";
import { useApi, useSession } from "../../shared/core";
import { asLanguage, formatCount, formatInstant } from "../../shared/i18n/format";
import { showReply } from "../../shared/reply";
import { Button } from "../../shared/ui/button";
import { ConfirmButton } from "../../shared/ui/confirm";
import { GoIcon } from "../../shared/ui/icons";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";

/** The texts of one release that answer a clause of the own section. */
function Insertions({ made }: { made: OwnInsertion[] }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  if (made.length === 0) return null;
  return (
    <ul className="flex flex-col gap-3 py-1">
      {made.map((one) => (
        <li key={`${one.clause_ref}:${one.text}`} className="flex flex-col gap-1 border border-rule bg-paper p-3">
          <p className="font-semibold text-xs">{t("releaseReview.clause", { clause: one.clause_ref ?? "?" })}</p>
          <p className="text-ink-2 text-xs">{one.quote}</p>
          <p className="break-words">{one.text}</p>
          <p>{t("polish.reason.given", { reason: one.reason ?? t("changeTrace.noReason") })}</p>
          <p className="text-ink-2 text-xs">
            {one.origin === "external" && `${t("material.external")} · `}
            {one.decided_with.kind === "draft"
              ? t("releaseReview.decidedWith.draft", { seq: formatCount(one.decided_with.seq, lng) })
              : t(`releaseReview.decidedWith.${one.decided_with.kind}`)}
          </p>
        </li>
      ))}
    </ul>
  );
}

/** An unknown list is not an empty one: the lead must not accept on the word that nothing changed here. */
function insertionsText(made: OwnInsertion[] | null) {
  if (made === null) return "releaseReview.insertionsNotListed" as const;
  return made.length === 0 ? ("releaseReview.insertionsElsewhere" as const) : ("releaseReview.insertions" as const);
}

/** The owner accepts the released bid for this section or sends it back (UC-10, N-11). */
export function ReleaseReviewPanel({
  tenderId,
  sectionKey,
  workspace,
}: {
  tenderId: TenderId;
  sectionKey: readonly unknown[];
  workspace: SectionWorkspace;
}) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const zone = useSession().time_zone;
  const queryClient = useQueryClient();
  const answers = useRef<HTMLDivElement>(null);
  const { release, section, tender } = workspace;

  const review = useMutation({
    mutationFn: ({
      approvalId,
      accepted,
    }: {
      approvalId: NonNullable<typeof release>["approval_id"];
      accepted: boolean;
    }) => api.reviewRelease({ tenderId, sectionId: section.section_id, approvalId, accepted }),
    onSuccess: async (updated) => {
      await showReply(queryClient, sectionKey, updated);
      // The button that was pressed is gone, so the focus moves to the answer that took its place.
      answers.current?.focus();
      for (const queryKey of [["desk", tenderId], ["final-polish", tenderId], ["my-in-app-alerts"], ["workpacks"]]) {
        void queryClient.invalidateQueries({ queryKey });
      }
    },
    // A refusal means that the release changed under this screen.
    onError: () => void queryClient.invalidateQueries({ queryKey: sectionKey }),
  });

  if (release === null) return null;
  const stands = tender.status === "approved";
  if (!stands && tender.status !== "open" && tender.status !== "with_authority") return null;

  const n = formatCount(release.round, lng);
  const latest = section.versions.at(-1);
  const seq = latest ? formatCount(latest.seq, lng) : "";
  const outcome = () => {
    if (stands) return release.review === "accepted" ? t("releaseReview.accepted") : null;
    if (release.review === null || release.review === "accepted") return t("releaseReview.reopened", { n });
    return latest && latest.created_at > release.released_at
      ? t("releaseReview.sentBackWithDraft", { n, seq })
      : t("releaseReview.sentBack", { n });
  };

  return (
    <Panel title={t("releaseReview.title", { n })}>
      {stands && (
        <div className="flex max-w-[var(--prose-measure)] flex-col gap-1 text-sm">
          <p>{t("releaseReview.releasedAt", { time: formatInstant(release.released_at, zone, lng) })}</p>
          <p>{latest ? t("releaseReview.draft", { seq }) : t("releaseReview.noDraft")}</p>
          {release.change_count > 0 && (
            <p>
              {t(insertionsText(release.insertions), {
                count: release.change_count,
                n: formatCount(release.change_count, lng),
              })}
            </p>
          )}
          <Insertions made={release.insertions ?? []} />
          {release.left_out.length > 0 && (
            <>
              <p>{t("releaseReview.leftOut")}</p>
              <Insertions made={release.left_out} />
            </>
          )}
          {release.review !== "accepted" && <p className="font-semibold">{t("releaseReview.ask")}</p>}
        </div>
      )}
      <div ref={answers} tabIndex={-1} className="flex flex-wrap items-center gap-3">
        {stands && release.review !== "accepted" && (
          <Button
            disabled={review.isPending}
            onClick={() => review.mutate({ approvalId: release.approval_id, accepted: true })}
          >
            <GoIcon />
            {t("releaseReview.accept")}
          </Button>
        )}
        {stands && (
          <ConfirmButton
            title={t("releaseReview.confirmTitle", { n })}
            body={t("releaseReview.confirmBody")}
            confirmLabel={t("releaseReview.confirmButton")}
            onConfirm={() => review.mutate({ approvalId: release.approval_id, accepted: false })}
            disabled={review.isPending}
          >
            {t("releaseReview.sendBack")}
          </ConfirmButton>
        )}
        <StatusRegion tone={stands ? "go" : "neutral"} message={outcome()} />
      </div>
      <InlineAlert message={review.isError ? t("releaseReview.failed") : null} />
    </Panel>
  );
}
