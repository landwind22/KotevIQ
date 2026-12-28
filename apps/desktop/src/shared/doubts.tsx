import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { type FormEvent, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { AuthorityDesk, Doubt, ReqId, TenderId, UtcMillis } from "../bindings/schema";
import { useApi } from "./core";
import { asLanguage, formatCount } from "./i18n/format";
import { isBeforeSubmission } from "./missing-items";
import { asOneLine } from "./one-line";
import { showReply } from "./reply";
import { Button } from "./ui/button";
import { Field, SelectInput, TextInput } from "./ui/field";
import { AlertIcon } from "./ui/icons";
import { InlineAlert } from "./ui/notice";

/** The panel that settles the flags, on the readiness screen. */
export const DOUBTS_ID = "ai-doubts";

/** A flag holds the release, and a settled one can change a requirement, so every screen of the tender reads again. */
export function useDeskUpdate(tenderId: TenderId) {
  const queryClient = useQueryClient();
  return async (updated: AuthorityDesk) => {
    await showReply(queryClient, ["desk", tenderId], updated);
    for (const query of ["readiness-detail", "final-polish", "change-trace", "operations"]) {
      void queryClient.invalidateQueries({ queryKey: [query, tenderId] });
    }
    void queryClient.invalidateQueries({ queryKey: ["my-section"] });
  };
}

/** The moment at which the text was accepted, or null when the doubt is about the requirement as it was read. */
export const acceptedAtOf = ({ about }: Doubt): UtcMillis | null =>
  about === "reading" ? null : about.inserted_text.accepted_at;

/** Open doubts about requirements that still count. The core counts the same ones (`TenderState::open_doubts`). */
export function openDoubts(desk: AuthorityDesk): Doubt[] {
  const live = new Set(desk.requirements.filter((r) => r.superseded === null).map((r) => r.req_id));
  return desk.doubts.filter((doubt) => doubt.settled === null && live.has(doubt.req_id));
}

/** A released text that the Authority found wrong. The next release goes without it. */
const wasStruck = (desk: AuthorityDesk, reqId: ReqId, acceptedAt: UtcMillis | null) =>
  desk.doubts.some(
    (doubt) => doubt.req_id === reqId && acceptedAtOf(doubt) === acceptedAt && doubt.settled?.outcome.kind === "struck",
  );

/** A tender document is the one source there is, so only a text can rest on a weak one. */
const KINDS = {
  reading: ["not_in_source", "wrong_words", "wrong_meaning"],
  text: ["not_in_source", "wrong_words", "wrong_meaning", "weak_source"],
} as const satisfies Record<string, readonly Doubt["kind"][]>;

interface Flagged {
  desk: AuthorityDesk;
  reqId: ReqId;
  acceptedAt?: UtcMillis | null;
}

function FlagForm({ desk, reqId, acceptedAt = null }: Flagged) {
  const { t } = useTranslation();
  const api = useApi();
  const tenderId = desk.tender.tender_id;
  const [kind, setKind] = useState<Doubt["kind"] | "">("");
  const [note, setNote] = useState("");
  const raise = useMutation({
    mutationFn: (sent: { kind: Doubt["kind"]; note: string }) =>
      api.raiseDoubt({ tenderId, reqId, acceptedAt, ...sent }),
    onSuccess: useDeskUpdate(tenderId),
  });
  return (
    <form
      className="flex max-w-[var(--prose-measure)] basis-full flex-col items-start gap-3 border border-rule bg-paper p-3 print:hidden"
      onSubmit={(event: FormEvent) => {
        event.preventDefault();
        if (kind !== "" && !raise.isPending) raise.mutate({ kind, note: asOneLine(note) });
      }}
    >
      <Field label={t("doubts.kindLabel")} className="self-stretch">
        <SelectInput
          surface="paper"
          required
          value={kind}
          onChange={(event) => setKind(event.target.value as Doubt["kind"] | "")}
        >
          <option value="">{t("doubts.chooseKind")}</option>
          {KINDS[acceptedAt === null ? "reading" : "text"].map((one) => (
            <option key={one} value={one}>
              {t(`doubts.kind.${one}`)}
            </option>
          ))}
        </SelectInput>
      </Field>
      <Field label={t("doubts.note")} hint={t("doubts.noteHint")} className="self-stretch">
        <TextInput
          surface="paper"
          type="text"
          required
          maxLength={200}
          value={note}
          onChange={(event) => setNote(event.target.value)}
        />
      </Field>
      <Button type="submit" disabled={raise.isPending}>
        {t("doubts.save")}
      </Button>
      <InlineAlert message={raise.isError ? t("doubts.failed") : null} />
    </form>
  );
}

/**
 * Says that the AI got one thing wrong. Only the screens of the Bid Manager and the Authority offer it (FR-107). It
 * stands in a wrapping row beside the source of that thing, and its form takes a line of its own.
 */
export function FlagAsWrong({ clause, ...flagged }: Flagged & { clause: string }) {
  const { t } = useTranslation();
  const [asking, setAsking] = useState(false);
  const state = useRef<HTMLParagraphElement>(null);
  const { desk, reqId, acceptedAt = null } = flagged;
  const isFlagged = openDoubts(desk).some((doubt) => doubt.req_id === reqId && acceptedAtOf(doubt) === acceptedAt);
  useEffect(() => {
    // The form that had the focus is gone, so the focus moves to the words that say what became of it.
    if (!isFlagged || !asking) return;
    state.current?.focus({ preventScroll: true });
    setAsking(false);
  }, [isFlagged, asking]);
  if (isFlagged || wasStruck(desk, reqId, acceptedAt)) {
    return (
      <p
        ref={state}
        tabIndex={-1}
        className="inline-flex items-center gap-1 font-semibold text-mid text-xs focus:outline-none"
      >
        <AlertIcon />
        {t(isFlagged ? "doubts.flagged" : "doubts.foundWrong")}
      </p>
    );
  }
  if (!isBeforeSubmission(desk.tender.status)) return null;
  return (
    <>
      <span className="print:hidden">
        <Button
          aria-expanded={asking}
          aria-label={t(acceptedAt === null ? "doubts.flagReading" : "doubts.flagText", { clause })}
          onClick={() => setAsking((open) => !open)}
        >
          {t("doubts.flag")}
        </Button>
      </span>
      {asking && <FlagForm {...flagged} />}
    </>
  );
}

/** Leads to the panel of the flags, from any screen of the tender. */
export function DoubtsLink({ tenderId }: { tenderId: TenderId }) {
  const { t } = useTranslation();
  return (
    <Link
      to="/tenders/$tenderId/readiness"
      params={{ tenderId }}
      hash={DOUBTS_ID}
      className="inline-flex min-h-[var(--control-min-h)] w-fit items-center font-medium underline underline-offset-2 print:hidden"
    >
      {t("doubts.see")}
    </Link>
  );
}

/** What the open flags mean for the bid as it stands. Once it is submitted, they change nothing. */
export function useOpenDoubtsText({ tender, readiness }: AuthorityDesk): string | null {
  const { t, i18n } = useTranslation();
  const open = readiness.open_doubts;
  if (open === 0 || !isBeforeSubmission(tender.status)) return null;
  return t(tender.status === "approved" ? "doubts.inRelease" : "doubts.holdRelease", {
    count: open,
    n: formatCount(open, asLanguage(i18n.language)),
  });
}

/** Says on another screen that flags are open, and leads to them. */
export function OpenDoubtsNotice({ desk }: { desk: AuthorityDesk }) {
  const text = useOpenDoubtsText(desk);
  if (text === null) return null;
  return (
    <div className="flex items-start gap-2 border border-mid bg-mid-wash px-4 py-3 text-ink text-sm">
      <span className="mt-0.5 text-mid">
        <AlertIcon />
      </span>
      <div className="flex max-w-[var(--prose-measure)] flex-col items-start gap-1">
        <p className="font-semibold">{text}</p>
        <DoubtsLink tenderId={desk.tender.tender_id} />
      </div>
    </div>
  );
}
