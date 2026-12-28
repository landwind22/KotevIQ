import { MutationCache, QueryCache, QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { type RouterHistory, RouterProvider } from "@tanstack/react-router";
import { useState } from "react";
import { I18nextProvider } from "react-i18next";
import { type Api, CoreRefusal } from "../bindings/api";
import type { SampleController } from "../bindings/sample-scenarios";
import { CoreProvider } from "../shared/core";
import { createI18n } from "../shared/i18n";
import type { Language } from "../shared/i18n/format";
import { createAppRouter } from "./router";

export interface AppProps {
  api: Api;
  language?: Language;
  history?: RouterHistory;
  clock?: () => number;
  sample?: SampleController | null;
  onMissingKey?: (key: string) => void;
}

export function App({ api, language = "en", history, clock, sample, onMissingKey }: AppProps) {
  const [{ queryClient, router, i18n }] = useState(() => {
    let appRouter: ReturnType<typeof createAppRouter> | null = null;
    const onError = async (error: Error) => {
      if (!(error instanceof CoreRefusal && error.code === "denied" && appRouter)) return;
      if (appRouter.state.location.pathname === "/locked") return;
      // The core gives the same answer for a disk that it may not write to. The screen says that itself.
      const lock = api.appLockAction({ action: "status", passcode: null, timeoutMinutes: null });
      if (!(await lock.then((status) => status.locked).catch(() => true))) return;
      void queryClient.cancelQueries();
      void appRouter.navigate({ to: "/locked", replace: true });
    };
    const queryClient = new QueryClient({
      queryCache: new QueryCache({ onError }),
      mutationCache: new MutationCache({ onError }),
      defaultOptions: {
        // The core runs on this PC. The library would hold every command back while the PC has no network.
        queries: {
          networkMode: "always",
          retry: false,
          staleTime: 10_000,
          refetchOnReconnect: false,
          refetchOnWindowFocus: false,
        },
        mutations: { networkMode: "always" },
      },
    });
    appRouter = createAppRouter({ api, queryClient }, history);
    return {
      queryClient,
      router: appRouter,
      i18n: createI18n(language, onMissingKey),
    };
  });
  return (
    <I18nextProvider i18n={i18n}>
      <CoreProvider api={api} {...(clock ? { clock } : {})} sample={sample ?? null}>
        <QueryClientProvider client={queryClient}>
          <RouterProvider router={router} />
        </QueryClientProvider>
      </CoreProvider>
    </I18nextProvider>
  );
}
