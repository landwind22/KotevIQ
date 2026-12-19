// How every screen reaches the core: the Api from the bindings, the signed-in session, a
// clock that tests can stop, and an optional sample-mode scenario controller (never in shell builds).
import { queryOptions, useSuspenseQuery } from "@tanstack/react-query";
import { createContext, type ReactNode, useContext, useEffect, useState } from "react";
import type { Api } from "../bindings/api";
import type { SampleController } from "../bindings/sample-scenarios";

const ApiContext = createContext<Api | null>(null);
const ClockContext = createContext<() => number>(Date.now);
const SampleContext = createContext<SampleController | null>(null);

export function CoreProvider({
  api,
  clock,
  sample,
  children,
}: {
  api: Api;
  clock?: () => number;
  sample?: SampleController | null;
  children: ReactNode;
}) {
  return (
    <ApiContext.Provider value={api}>
      <ClockContext.Provider value={clock ?? Date.now}>
        <SampleContext.Provider value={sample ?? null}>{children}</SampleContext.Provider>
      </ClockContext.Provider>
    </ApiContext.Provider>
  );
}

export function useApi(): Api {
  const api = useContext(ApiContext);
  if (api === null) throw new Error("useApi needs a CoreProvider");
  return api;
}

export function useSampleController(): SampleController | null {
  return useContext(SampleContext);
}

export const sessionQuery = (api: Api) => queryOptions({ queryKey: ["session"], queryFn: () => api.session() });

export function useSession() {
  return useSuspenseQuery(sessionQuery(useApi())).data;
}

/** The current instant, refreshed every `everyMs` and whenever the sample scenario changes. */
export function useNow(everyMs = 30_000): number {
  const clock = useContext(ClockContext);
  const sample = useContext(SampleContext);
  const [now, setNow] = useState(clock);
  useEffect(() => {
    setNow(clock());
    const timer = setInterval(() => setNow(clock()), everyMs);
    const unsub = sample?.subscribe(() => setNow(clock()));
    return () => {
      clearInterval(timer);
      unsub?.();
    };
  }, [clock, everyMs, sample]);
  return now;
}
