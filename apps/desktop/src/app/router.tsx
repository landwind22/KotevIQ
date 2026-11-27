import type { QueryClient } from "@tanstack/react-query";
import {
  createRootRouteWithContext,
  createRoute,
  createRouter,
  type RouterHistory,
  redirect,
} from "@tanstack/react-router";
import type { Api } from "../bindings/api";
import { TenderId } from "../bindings/schema";
import { AlertsScreen } from "../features/alerts/AlertsScreen";
import { DeskScreen } from "../features/authority-desk/DeskScreen";
import { FinalPolishScreen } from "../features/final-polish/FinalPolishScreen";
import { PilotMetricsScreen } from "../features/pilot-metrics/PilotMetricsScreen";
import { ReadinessScreen } from "../features/readiness/ReadinessScreen";
import { SectionWorkspaceScreen } from "../features/section-workspace/SectionWorkspaceScreen";
import { sessionQuery } from "../shared/core";
import { ErrorScreen, NoTender, Shell } from "./Shell";
import { SCREENS_BY_ROLE, type Screen } from "./screens";

interface RouterContext {
  api: Api;
  queryClient: QueryClient;
}

const loadSession = ({ context }: { context: RouterContext }) =>
  context.queryClient.ensureQueryData(sessionQuery(context.api));

const rootRoute = createRootRouteWithContext<RouterContext>()({
  loader: loadSession,
  component: Shell,
  errorComponent: ErrorScreen,
});

const indexRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/",
  beforeLoad: async ({ context }) => {
    const session = await loadSession({ context });
    if (session.current_tender_id !== null) {
      throw redirect({
        to: `/tenders/$tenderId/${SCREENS_BY_ROLE[session.role][0]}`,
        params: { tenderId: session.current_tender_id },
      });
    }
  },
  component: NoTender,
});

const tenderRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "tenders/$tenderId",
  params: {
    parse: ({ tenderId }) => ({ tenderId: TenderId.parse(tenderId) }),
    stringify: ({ tenderId }) => ({ tenderId }),
  },
});

function screenRoute<P extends Screen>(path: P, Component: (props: { tenderId: TenderId }) => React.ReactNode) {
  const route = createRoute({
    getParentRoute: () => tenderRoute,
    path,
    beforeLoad: async ({ context }) => {
      const session = await loadSession({ context });
      if (!SCREENS_BY_ROLE[session.role].includes(path)) throw redirect({ to: "/" });
    },
    component: function ScreenRoute() {
      return <Component tenderId={tenderRoute.useParams().tenderId} />;
    },
  });
  return route;
}

const routeTree = rootRoute.addChildren([
  indexRoute,
  tenderRoute.addChildren([
    screenRoute("desk", DeskScreen),
    screenRoute("my-section", SectionWorkspaceScreen),
    screenRoute("readiness", ReadinessScreen),
    screenRoute("final-polish", FinalPolishScreen),
    screenRoute("alerts", AlertsScreen),
    screenRoute("pilot-metrics", PilotMetricsScreen),
  ]),
]);

export function createAppRouter(context: RouterContext, history?: RouterHistory) {
  return createRouter({ routeTree, context, ...(history ? { history } : {}), defaultErrorComponent: ErrorScreen });
}

declare module "@tanstack/react-router" {
  interface Register {
    router: ReturnType<typeof createAppRouter>;
  }
}
