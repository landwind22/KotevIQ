import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import type { OfferedPassage, TenderId } from "../../bindings/schema";
import { useApi } from "../../shared/core";
import { OfferedRows, offersKey, useOfferedWhat, useOffers } from "../../shared/offers";
import { showReply } from "../../shared/reply";
import { Button } from "../../shared/ui/button";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";

const OFFERS_ID = "offered-passages";

/** What the Bid Manager offered so far, each with a way to take it back. */
export function OwnOffers({ tenderId }: { tenderId: TenderId }) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const { data, isError } = useOffers(tenderId);
  const what = useOfferedWhat();
  const withdraw = useMutation({
    mutationFn: (offer: OfferedPassage) => api.withdrawOffer({ tenderId, offerId: offer.offer_id }),
    onSuccess: async (updated) => {
      await showReply(queryClient, offersKey(tenderId), updated);
      // The button goes away with the passage, and the focus with it.
      document.getElementById(OFFERS_ID)?.focus({ preventScroll: true });
    },
  });
  return (
    <Panel id={OFFERS_ID} tabIndex={-1} title={t("offers.mine.title")}>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("offers.mine.body")}</p>
      {data?.closed && <p className="max-w-[var(--prose-measure)] text-sm">{t(`offers.closed.${data.closed}`)}</p>}
      {data?.unsent && <p className="max-w-[var(--prose-measure)] text-mid text-sm">{t("offers.mine.unsent")}</p>}
      {data?.offers.length === 0 && data.closed === null && <p className="text-sm">{t("offers.mine.empty")}</p>}
      {data && data.offers.length > 0 && (
        <OfferedRows
          offers={data.offers}
          label={t("offers.mine.title")}
          action={(offer) => (
            <Button
              aria-label={t("offers.withdrawOne", { what: what(offer) })}
              disabled={withdraw.isPending}
              onClick={() => withdraw.mutate(offer)}
            >
              {t("offers.withdraw")}
            </Button>
          )}
        />
      )}
      <StatusRegion
        message={
          withdraw.isSuccess
            ? t(data?.unsent ? "offers.withdrawnLater" : "offers.withdrawn", {
                title: withdraw.variables.title,
              })
            : null
        }
      />
      <InlineAlert message={isError ? t("offers.readFailed") : withdraw.isError ? t("offers.withdrawFailed") : null} />
    </Panel>
  );
}
