import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { type RouterHistory, RouterProvider } from "@tanstack/react-router";
import { useState } from "react";
import { I18nextProvider } from "react-i18next";
import type { Api } from "../bindings/api";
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
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: 10_000 } } });
    return {
      queryClient,
      router: createAppRouter({ api, queryClient }, history),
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
