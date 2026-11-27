// How every screen reaches the core: the Api from the bindings, the signed-in session, and a
// clock that tests can stop.
import { queryOptions, useSuspenseQuery } from "@tanstack/react-query";
import { createContext, type ReactNode, useContext, useEffect, useState } from "react";
import type { Api } from "../bindings/api";

const ApiContext = createContext<Api | null>(null);
const ClockContext = createContext<() => number>(Date.now);

export function CoreProvider({ api, clock, children }: { api: Api; clock?: () => number; children: ReactNode }) {
  return (
    <ApiContext.Provider value={api}>
      <ClockContext.Provider value={clock ?? Date.now}>{children}</ClockContext.Provider>
    </ApiContext.Provider>
  );
}

export function useApi(): Api {
  const api = useContext(ApiContext);
  if (api === null) throw new Error("useApi needs a CoreProvider");
  return api;
}

export const sessionQuery = (api: Api) => queryOptions({ queryKey: ["session"], queryFn: () => api.session() });

export function useSession() {
  return useSuspenseQuery(sessionQuery(useApi())).data;
}

/** The current instant, refreshed every `everyMs`. */
export function useNow(everyMs = 30_000): number {
  const clock = useContext(ClockContext);
  const [now, setNow] = useState(clock);
  useEffect(() => {
    const timer = setInterval(() => setNow(clock()), everyMs);
    return () => clearInterval(timer);
  }, [clock, everyMs]);
  return now;
}
