import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useRef } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../bindings/api";
import { isAsked } from "../bindings/gates";
import type { AuthorityDesk, MissingItem, TenderId, TenderStatus } from "../bindings/schema";
import { useApi, useNow } from "./core";
import { asLanguage, formatInstant } from "./i18n/format";
import { Button } from "./ui/button";
import { BlockedIcon } from "./ui/icons";

export type OpenItem = Extract<MissingItem, { status: "open" | "requested" }>;

export const isOpenItem = (item: MissingItem): item is OpenItem =>
  item.status === "open" || item.status === "requested";

/** The core changes the work of a tender only until the bid is submitted. */
export const isBeforeSubmission = (status: TenderStatus): boolean =>
  status === "draft" || status === "open" || status === "with_authority" || status === "approved";

/**
 * The items that somebody still has to find. An item goes with its clause: once an addendum withdraws or replaces the
 * clause, or it does not apply, nobody has to look for it any more (mirrors `TenderState::open_items`).
 */
export function openItems(desk: Pick<AuthorityDesk, "missing_items" | "requirements">): OpenItem[] {
  const asked = new Set(desk.requirements.filter(isAsked).map((req) => req.req_id));
  return desk.missing_items.filter(isOpenItem).filter((item) => asked.has(item.req_id));
}

/**
 * The one moment at which everything still open is due, for every key holder: the client's submission deadline, where
 * the tender is.
 */
export function SharedDueDate({ tender }: { tender: AuthorityDesk["tender"] }) {
  const { t, i18n } = useTranslation();
  const now = useNow();
  const deadline = tender.confirmed?.deadline;
  const isPast = deadline !== undefined && now >= deadline.at;
  // The app learns of the submission only with the outcome. A released bid has gone out once the deadline has passed.
  const hasGoneOut = !isBeforeSubmission(tender.status) || (tender.status === "approved" && isPast);
  if (hasGoneOut) return <p className="text-ink-2 text-sm">{t("bucket.goneOut")}</p>;
  if (!deadline) return <p className="text-ink-2 text-sm">{t("bucket.dueUnknown")}</p>;
  const when = formatInstant(deadline.at, deadline.tz, asLanguage(i18n.language));
  if (!isPast) return <p className="text-ink-2 text-sm">{t("bucket.dueForAll", { when })}</p>;
  return (
    <p className="flex items-start gap-1 font-semibold text-nogo text-sm">
      <BlockedIcon />
      {t("bucket.wasDueForAll", { when })}
    </p>
  );
}

/**
 * Notes that somebody has asked for the item. It stands in the `li` of the item, which then says so.
 * `onOutcome` gets the words of a failure, or null when an earlier one no longer counts.
 */
export function AskedForButton({
  tenderId,
  item,
  onOutcome,
}: {
  tenderId: TenderId;
  item: OpenItem;
  onOutcome: (failure: string | null) => void;
}) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const button = useRef<HTMLButtonElement>(null);
  const ask = useMutation({
    mutationFn: () => api.requestMissingItem({ tenderId, itemId: item.item_id }),
    onMutate: () => onOutcome(null),
    onError: (error) => {
      const isPrivate = error instanceof CoreRefusal && error.code === "not_allowed";
      onOutcome(t(isPrivate ? "workspace.privateEditRefused" : "missingItem.failed"));
    },
    onSuccess: () => {
      // The button goes away once the item is asked for, so the focus moves to the line that says so.
      const line = button.current?.closest("li");
      if (!line) return;
      line.tabIndex = -1;
      line.focus({ preventScroll: true });
    },
    onSettled: () =>
      Promise.all(
        [["desk", tenderId], ["my-section"], ["my-in-app-alerts"]].map((queryKey) =>
          queryClient.invalidateQueries({ queryKey }),
        ),
      ),
  });
  if (item.status !== "open") return null;
  return (
    <Button
      ref={button}
      disabled={ask.isPending}
      aria-label={t("missingItem.askedForItem", { brief: item.brief })}
      onClick={() => ask.mutate()}
    >
      {t("missingItem.askedFor")}
    </Button>
  );
}
