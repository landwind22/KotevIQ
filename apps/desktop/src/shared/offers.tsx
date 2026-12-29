import { useQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { OfferedPassage, ReqId, TenderId } from "../bindings/schema";
import { useApi, useSession } from "./core";
import { asLanguage, formatCount, formatInstant, formatPlainDate } from "./i18n/format";
import { OwnershipChip } from "./ownership-chip";
import { MoreRows, useFirstRows } from "./ui/long-list";
import { InlineAlert } from "./ui/notice";
import { Panel } from "./ui/panel";

export const offersKey = (tenderId: TenderId) => ["offered-passages", tenderId];

/** What the Bid Manager offers to the Authority (FR-110). The core refuses it to a lead. */
export function useOffers(tenderId: TenderId) {
  const api = useApi();
  // It is read by itself too: the core does not count it as activity, which would hold off the lock (FR-74).
  return useQuery({
    queryKey: offersKey(tenderId),
    queryFn: () => api.offeredPassages({ tenderId }),
    refetchInterval: 30_000,
  });
}

/** Tells one passage from another in the name of a button: its document, its page and the requirement. */
export function useOfferedWhat() {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  return (offer: OfferedPassage) =>
    [
      offer.title,
      offer.page !== null && t("material.page", { page: formatCount(offer.page, lng) }),
      offer.clause_ref === null
        ? t("sourceViewer.pageOnly", { page: formatCount(offer.clause_page, lng) })
        : t("explain.clause", { clause: offer.clause_ref, page: formatCount(offer.clause_page, lng) }),
    ]
      .filter(Boolean)
      .join(", ");
}

function OfferedRow({ offer, action }: { offer: OfferedPassage; action?: ReactNode }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const { role, time_zone: userZone } = useSession();
  const place =
    offer.clause_ref === null
      ? t("sourceViewer.pageOnly", { page: formatCount(offer.clause_page, lng) })
      : t("explain.clause", { clause: offer.clause_ref, page: formatCount(offer.clause_page, lng) });
  return (
    <li className="flex flex-col gap-2 border border-rule bg-paper p-3 text-sm">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="flex min-w-0 flex-col gap-1">
          <p className="font-semibold">{place}</p>
          <p className="max-w-[var(--prose-measure)] break-words text-ink-2 text-xs">{offer.quote}</p>
        </div>
        {action}
      </div>
      {!offer.stands && <p className="text-mid">{t("offers.clauseGone")}</p>}
      <div className="flex flex-wrap items-center gap-2">
        <p className="min-w-0 break-words font-medium">{offer.title}</p>
        <OwnershipChip ownership={offer.ownership} />
      </div>
      {offer.withheld !== null && (
        <p className="max-w-[var(--prose-measure)] text-mid">
          {t(role === "authority" ? `offers.withheld.${offer.withheld}` : "offers.held")}
        </p>
      )}
      {!offer.may_prove && (
        <p className="max-w-[var(--prose-measure)] text-mid">
          {t(offer.ownership === "not_ours" ? "offers.fromTender" : "offers.noProof")}
        </p>
      )}
      <blockquote className="max-w-[var(--prose-measure)] whitespace-pre-line break-words border-rule-strong border-l-2 pl-3">
        {offer.passage}
      </blockquote>
      {offer.note !== null && (
        <p className="max-w-[var(--prose-measure)] break-words">
          {t("offers.why")} {offer.note}
        </p>
      )}
      <p className="text-ink-2 text-xs">
        {[
          offer.page !== null && t("material.page", { page: formatCount(offer.page, lng) }),
          offer.doc_date !== null && t("explain.dated", { date: formatPlainDate(offer.doc_date, lng) }),
          t("offers.by", { person: offer.by_person }),
          formatInstant(offer.offered_at, userZone, lng),
        ]
          .filter(Boolean)
          .join(" · ")}
      </p>
    </li>
  );
}

export function OfferedRows({
  offers,
  label,
  action,
}: {
  offers: readonly OfferedPassage[];
  label: string;
  action?: (offer: OfferedPassage) => ReactNode;
}) {
  const list = useFirstRows(offers);
  return (
    <>
      <ul aria-label={label} className="flex flex-col gap-2">
        {list.rows.map((offer) => (
          <OfferedRow key={offer.offer_id} offer={offer} action={action?.(offer)} />
        ))}
      </ul>
      <MoreRows list={list} />
    </>
  );
}

/** Says that the draft for a requirement rests on what the Bid Manager offered. */
export function OfferedFirst({ tenderId, reqId }: { tenderId: TenderId; reqId: ReqId }) {
  const { t } = useTranslation();
  const isOffered = useOffers(tenderId).data?.offers.some(
    (offer) => offer.req_id === reqId && offer.may_prove && offer.withheld === null,
  );
  return isOffered ? <p className="max-w-[var(--prose-measure)] text-sm">{t("offers.usedFirst")}</p> : null;
}

/** What the Authority can do when no file on this PC answers a requirement. Without a shared folder nobody can offer. */
export function AskForOffer({ tenderId }: { tenderId: TenderId }) {
  const { t } = useTranslation();
  const canOffer = useOffers(tenderId).data?.closed === null;
  return canOffer ? <p className="max-w-[var(--prose-measure)] text-sm">{t("offers.ask")}</p> : null;
}

/** The passages that a Bid Manager offers, where the Authority decides what goes into the bid. */
export function OffersForAuthority({ tenderId }: { tenderId: TenderId }) {
  const { t } = useTranslation();
  const { data, isError } = useOffers(tenderId);
  const offers = data?.offers ?? [];
  if (offers.length === 0 && !isError) return null;
  return (
    <Panel title={t("offers.theirs.title")}>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("offers.theirs.body")}</p>
      {offers.length > 0 && <OfferedRows offers={offers} label={t("offers.theirs.title")} />}
      <InlineAlert message={isError ? t("offers.readFailed") : null} />
    </Panel>
  );
}
