import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { TenderId } from "../../bindings/schema";
import { useSession } from "../../shared/core";
import { HeritageCount, HeritageHitRow } from "../../shared/heritage-hit";
import { useHeritageSearch } from "../../shared/heritage-search";
import { LibraryPassages } from "../../shared/library-passages";
import { Button } from "../../shared/ui/button";
import { Field, TextInput } from "../../shared/ui/field";
import { SearchIcon } from "../../shared/ui/icons";
import { InlineAlert } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";
import { OfferPassage } from "./OfferPassage";

/**
 * Searches the documents on this PC. The Authority and the Bid Manager need no section of their own for it, and the
 * PC of either may hold the better document (FR-84).
 */
export function PastBidSearch({ tenderId }: { tenderId: TenderId }) {
  const { t } = useTranslation();
  const [input, setInput] = useState("");
  const { search, hits, library, isSearching, hasFailed } = useHeritageSearch(tenderId, null);
  const isBidManager = useSession().role === "bid_manager";
  return (
    <Panel title={t("operations.pastBids.title")}>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">
        {t(isBidManager ? "operations.pastBids.bodyOffer" : "operations.pastBids.body")}
      </p>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          search(input);
        }}
        className="flex flex-wrap items-end gap-3"
      >
        <Field label={t("workspace.heritageLabel")} className="min-w-[min(100%,13rem)] flex-1">
          <TextInput
            type="search"
            maxLength={200}
            required
            value={input}
            onChange={(event) => setInput(event.target.value)}
            placeholder={t("workspace.heritagePlaceholder")}
            className="w-full"
          />
        </Field>
        <Button type="submit" disabled={isSearching}>
          <SearchIcon />
          {t("workspace.heritageSubmit")}
        </Button>
      </form>
      <InlineAlert message={hasFailed ? t("workspace.heritageError") : null} />
      <HeritageCount
        hits={hits}
        library={library.length}
        empty={t("operations.pastBids.empty")}
        noFolder={t("workspace.heritageNoFolder")}
      />
      {hits && hits.length > 0 && (
        <ul aria-label={t("operations.pastBids.found")} className="flex flex-col gap-2">
          {hits.map((hit) => (
            <HeritageHitRow key={hit.hit_id} hit={hit}>
              {isBidManager && !hit.is_held && <OfferPassage tenderId={tenderId} hit={hit} />}
            </HeritageHitRow>
          ))}
        </ul>
      )}
      <LibraryPassages passages={library} />
    </Panel>
  );
}
