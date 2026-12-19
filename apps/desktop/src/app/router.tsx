import type { QueryClient } from "@tanstack/react-query";
import {
  createRootRouteWithContext,
  createRoute,
  createRouter,
  type RouterHistory,
  redirect,
} from "@tanstack/react-router";
import { type ComponentType, lazy, Suspense } from "react";
import { type Api, CoreRefusal } from "../bindings/api";
import { TenderId } from "../bindings/schema";
import { DeskScreen } from "../features/authority-desk/DeskScreen";
import { SectionWorkspaceScreen } from "../features/section-workspace/SectionWorkspaceScreen";
import { sessionQuery } from "../shared/core";
import { BareShell, ErrorScreen, NoTender, Shell } from "./Shell";
import { SCREENS_BY_ROLE, type Screen } from "./screens";

// Secondary routes split into separate chunks so first paint parses only the landing workspace.
const EnrolScreen = lazy(() => import("../features/enrolment/EnrolScreen").then((m) => ({ default: m.EnrolScreen })));
const ReadinessScreen = lazy(() =>
  import("../features/readiness/ReadinessScreen").then((m) => ({ default: m.ReadinessScreen })),
);
const FinalPolishScreen = lazy(() =>
  import("../features/final-polish/FinalPolishScreen").then((m) => ({ default: m.FinalPolishScreen })),
);
const AlertsScreen = lazy(() => import("../features/alerts/AlertsScreen").then((m) => ({ default: m.AlertsScreen })));
const PilotMetricsScreen = lazy(() =>
  import("../features/pilot-metrics/PilotMetricsScreen").then((m) => ({ default: m.PilotMetricsScreen })),
);

interface RouterContext {
  api: Api;
  queryClient: QueryClient;
}

const loadSession = ({ context }: { context: RouterContext }) =>
  context.queryClient.ensureQueryData(sessionQuery(context.api));

async function enrolled(context: RouterContext): Promise<boolean> {
  try {
    await loadSession({ context });
    return true;
  } catch (error) {
    if (error instanceof CoreRefusal && error.code === "not_enrolled") return false;
    throw error;
  }
}

const rootRoute = createRootRouteWithContext<RouterContext>()({ errorComponent: ErrorScreen });

const appRoute = createRoute({
  getParentRoute: () => rootRoute,
  id: "app",
  beforeLoad: async ({ context }) => {
    if (!(await enrolled(context))) throw redirect({ to: "/enrol" });
  },
  component: Shell,
});

const enrolRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "enrol",
  beforeLoad: async ({ context }) => {
    if (await enrolled(context)) throw redirect({ to: "/" });
  },
  component: () => (
    <BareShell>
      <Suspense fallback={null}>
        <EnrolScreen />
      </Suspense>
    </BareShell>
  ),
});

const indexRoute = createRoute({
  getParentRoute: () => appRoute,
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
  getParentRoute: () => appRoute,
  path: "tenders/$tenderId",
  params: {
    parse: ({ tenderId }) => ({ tenderId: TenderId.parse(tenderId) }),
    stringify: ({ tenderId }) => ({ tenderId }),
  },
});

function screenRoute<P extends Screen>(path: P, Component: ComponentType<{ tenderId: TenderId }>) {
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
  enrolRoute,
  appRoute.addChildren([
    indexRoute,
    tenderRoute.addChildren([
      screenRoute("desk", DeskScreen),
      screenRoute("my-section", SectionWorkspaceScreen),
      screenRoute("readiness", ReadinessScreen),
      screenRoute("final-polish", FinalPolishScreen),
      screenRoute("alerts", AlertsScreen),
      screenRoute("pilot-metrics", PilotMetricsScreen),
    ]),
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
