import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import type { TenderId } from "../bindings/schema";
import { useApi, useSession } from "./core";

/**
 * Searches the documents on this PC, first with `firstWords`, or not at all while they are null. The same words asked
 * again search again: the first try may have failed, or a folder was indexed since.
 */
export function useHeritageSearch(tenderId: TenderId, firstWords: string | null) {
  const api = useApi();
  const session = useSession();
  const [words, setWords] = useState(firstWords);
  const queryKey = ["heritage-search", session.key_id, tenderId, words];
  const result = useQuery({
    queryKey,
    queryFn: () => api.heritageSearch({ tenderId, query: words ?? "" }),
    enabled: words !== null,
  });
  const search = (input: string) => {
    const next = input.replace(/\p{Cc}/gu, "").trim();
    if (next === words) void result.refetch();
    else setWords(next);
  };
  const { hits, library = [] } = result.data ?? {};
  return { queryKey, search, hits, library, isSearching: result.isFetching, hasFailed: result.isError };
}
