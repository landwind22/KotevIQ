import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import { isAsked } from "../../bindings/gates";
import type { HeritageHit, ReqId, TenderId } from "../../bindings/schema";
import { useApi } from "../../shared/core";
import { asLanguage, formatCount } from "../../shared/i18n/format";
import { offersKey, useOffers } from "../../shared/offers";
import { asOneLine } from "../../shared/one-line";
import { showReply } from "../../shared/reply";
import { Button } from "../../shared/ui/button";
import { Field, SelectInput, TextInput } from "../../shared/ui/field";
import { InlineAlert } from "../../shared/ui/notice";

interface Props {
  tenderId: TenderId;
  hit: HeritageHit;
}

function OfferForm({ tenderId, hit, onDone }: Props & { onDone: () => void }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const queryClient = useQueryClient();
  const [reqId, setReqId] = useState<ReqId | "">("");
  const [note, setNote] = useState("");
  const desk = useQuery({ queryKey: ["desk", tenderId], queryFn: () => api.authorityDesk({ tenderId }) });
  const requirements = desk.data?.requirements.filter(isAsked) ?? [];
  const chosen = requirements.find((r) => r.req_id === reqId);
  const offer = useMutation({
    mutationFn: (wanted: ReqId) =>
      api.offerPassage({
        tenderId,
        reqId: wanted,
        contentHash: hit.content_hash,
        passageHash: hit.passage_hash,
        note: asOneLine(note) || null,
      }),
    onSuccess: async (updated) => {
      await showReply(queryClient, offersKey(tenderId), updated);
      onDone();
    },
  });
  const isRefused = offer.error instanceof CoreRefusal && offer.error.code === "refused";
  let failure = desk.isError ? t("offers.noRequirements") : null;
  if (offer.isError) failure = t(isRefused ? "offers.refused" : "offers.failed");
  return (
    <form
      className="flex flex-col items-start gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        if (reqId !== "" && !offer.isPending) offer.mutate(reqId);
      }}
    >
      <Field label={t("offers.requirement")} className="w-full max-w-[var(--prose-measure)]">
        <SelectInput
          surface="paper"
          required
          value={reqId}
          onChange={(event) => setReqId(event.target.value as ReqId | "")}
        >
          <option value="">{t("offers.choose")}</option>
          {requirements.map((r) => (
            <option key={r.req_id} value={r.req_id}>
              {r.clause_ref === null
                ? t("sourceViewer.pageOnly", { page: formatCount(r.page, lng) })
                : t("explain.clause", { clause: r.clause_ref, page: formatCount(r.page, lng) })}
            </option>
          ))}
        </SelectInput>
      </Field>
      {chosen && (
        <blockquote className="max-w-[var(--prose-measure)] break-words border-rule-strong border-l-2 pl-3 text-sm">
          {chosen.quote}
        </blockquote>
      )}
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("offers.whole")}</p>
      <Field label={t("offers.note")} hint={t("offers.noteHint")} className="w-full max-w-[var(--prose-measure)]">
        <TextInput surface="paper" maxLength={200} value={note} onChange={(event) => setNote(event.target.value)} />
      </Field>
      <Button type="submit" disabled={offer.isPending}>
        {t("offers.send")}
      </Button>
      <InlineAlert message={failure} />
    </form>
  );
}

/** Lets the Bid Manager offer one passage to the Authority. A document of others proves nothing, so it has no button. */
export function OfferPassage({ tenderId, hit }: Props) {
  const { t, i18n } = useTranslation();
  const [isOpen, setIsOpen] = useState(false);
  const [hasSent, setHasSent] = useState(false);
  const sent = useRef<HTMLParagraphElement>(null);
  const { data } = useOffers(tenderId);
  const isOffered = data?.offers.some((o) => o.title === hit.title && o.passage.startsWith(hit.excerpt)) ?? false;
  useEffect(() => {
    // The form that had the focus is gone, so the focus moves to the words that say what became of it.
    if (!isOffered || !hasSent) return;
    sent.current?.focus({ preventScroll: true });
    setHasSent(false);
  }, [isOffered, hasSent]);
  if (data?.closed !== null || hit.ownership === "not_ours" || hit.origin === "external") return null;
  const page = hit.page !== null && t("material.page", { page: formatCount(hit.page, asLanguage(i18n.language)) });
  const what = [hit.title, page].filter(Boolean).join(", ");
  return (
    <>
      <Button
        aria-expanded={isOpen}
        aria-label={t("offers.buttonFor", { what })}
        onClick={() => setIsOpen((was) => !was)}
      >
        {t("offers.button")}
      </Button>
      {isOpen && (
        <OfferForm
          tenderId={tenderId}
          hit={hit}
          onDone={() => {
            setIsOpen(false);
            setHasSent(true);
          }}
        />
      )}
      {isOffered && (
        <p ref={sent} tabIndex={-1} className="max-w-[var(--prose-measure)] text-sm focus:outline-none">
          {t(data.unsent ? "offers.sentLater" : "offers.sent")}
        </p>
      )}
    </>
  );
}
