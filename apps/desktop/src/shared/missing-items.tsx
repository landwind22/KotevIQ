import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useRef } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../bindings/api";
import type { MissingItem, TenderId, TenderStatus } from "../bindings/schema";
import { useApi } from "./core";
import { Button } from "./ui/button";

export type OpenItem = Extract<MissingItem, { status: "open" | "requested" }>;

export const isOpenItem = (item: MissingItem): item is OpenItem =>
  item.status === "open" || item.status === "requested";

/** The core changes the work of a tender only until the bid is submitted. */
export const isBeforeSubmission = (status: TenderStatus): boolean =>
  status === "draft" || status === "open" || status === "with_authority" || status === "approved";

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
      Promise.all([["desk", tenderId], ["my-section"]].map((queryKey) => queryClient.invalidateQueries({ queryKey }))),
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
