import { useMutation, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { useTranslation } from "react-i18next";
import type { TenderId } from "../../bindings/schema";
import { useApi } from "../../shared/core";
import type { OpenItem } from "../../shared/missing-items";
import { Button } from "../../shared/ui/button";
import { Field, TextInput } from "../../shared/ui/field";
import { InlineAlert } from "../../shared/ui/notice";

/** The Authority closes a missing item without the document, with the reason that everyone reads (FR-15). */
export function WaiveItem({
  tenderId,
  item,
  onWaived,
}: {
  tenderId: TenderId;
  item: OpenItem;
  onWaived: (brief: string) => void;
}) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const [asking, setAsking] = useState(false);
  const [reason, setReason] = useState("");
  const waive = useMutation({
    mutationFn: () => api.waiveMissingItem({ tenderId, itemId: item.item_id, reason: reason.trim() }),
    onSuccess: () => {
      onWaived(item.brief);
      void queryClient.invalidateQueries({ queryKey: ["desk", tenderId] });
      void queryClient.invalidateQueries({ queryKey: ["change-trace", tenderId] });
      void queryClient.invalidateQueries({ queryKey: ["my-section"] });
    },
  });
  return (
    <>
      <Button
        aria-expanded={asking}
        aria-label={t("missingItem.waiveItem", { brief: item.brief })}
        onClick={() => setAsking((open) => !open)}
      >
        {t("missingItem.waive")}
      </Button>
      {asking && (
        <form
          className="flex basis-full flex-col items-start gap-3 border border-rule bg-paper p-3"
          onSubmit={(event: FormEvent) => {
            event.preventDefault();
            if (reason.trim() !== "") waive.mutate();
          }}
        >
          <Field label={t("missingItem.reason")} hint={t("missingItem.waiveHint")} className="self-stretch">
            <TextInput
              surface="paper"
              type="text"
              required
              maxLength={200}
              value={reason}
              onChange={(event) => setReason(event.target.value)}
            />
          </Field>
          <Button type="submit" disabled={waive.isPending}>
            {t("missingItem.waiveSave")}
          </Button>
          <InlineAlert message={waive.isError ? t("missingItem.failed") : null} />
        </form>
      )}
    </>
  );
}
