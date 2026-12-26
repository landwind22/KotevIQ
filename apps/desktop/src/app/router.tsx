import type { QueryClient } from "@tanstack/react-query";
import {
  createRootRouteWithContext,
  createRoute,
  createRouter,
  type RouterHistory,
  redirect,
} from "@tanstack/react-router";
import { type ComponentType, lazy, Suspense } from "react";
import { useTranslation } from "react-i18next";
import { type Api, CoreRefusal } from "../bindings/api";
import { TenderId } from "../bindings/schema";
import { DeskScreen } from "../features/authority-desk/DeskScreen";
import { SectionWorkspaceScreen } from "../features/section-workspace/SectionWorkspaceScreen";
import { ScreenLoading, useArrival } from "../shared/arrival";
import { sessionQuery, useSession } from "../shared/core";
import { BareShell, ErrorScreen, LockScreen, Shell } from "./Shell";
import { RUNS_THE_BID, SCREEN_LABEL, SCREENS_BY_ROLE, type Screen } from "./screens";

// Secondary routes split into separate chunks so first paint parses only the landing workspace.
const EnrolScreen = lazy(() => import("../features/enrolment/EnrolScreen").then((m) => ({ default: m.EnrolScreen })));
const ReadinessScreen = lazy(() =>
  import("../features/readiness/ReadinessScreen").then((m) => ({ default: m.ReadinessScreen })),
);
const FinalPolishScreen = lazy(() =>
  import("../features/final-polish/FinalPolishScreen").then((m) => ({ default: m.FinalPolishScreen })),
);
const AlertsScreen = lazy(() => import("../features/alerts/AlertsScreen").then((m) => ({ default: m.AlertsScreen })));
const OperationsScreen = lazy(() =>
  import("../features/operations/OperationsScreen").then((m) => ({ default: m.OperationsScreen })),
);
const NoTenderScreen = lazy(() =>
  import("../features/organisation/NoTenderScreen").then((m) => ({ default: m.NoTenderScreen })),
);
const OrganisationScreen = lazy(() =>
  import("../features/organisation/OrganisationScreen").then((m) => ({ default: m.OrganisationScreen })),
);
const PilotMetricsScreen = lazy(() =>
  import("../features/pilot-metrics/PilotMetricsScreen").then((m) => ({ default: m.PilotMetricsScreen })),
);

interface RouterContext {
  api: Api;
  queryClient: QueryClient;
}

const loadSession = ({ context }: { context: RouterContext }) =>
  context.queryClient.ensureQueryData(sessionQuery(context.api));

/**
 * Asks the core before every screen: a session and queries still in the cache would otherwise draw a
 * recently visited screen on a PC that has locked since (FR-74). Reading the status is not activity.
 */
async function sessionGate(context: RouterContext): Promise<"ok" | "locked" | "not_enrolled"> {
  try {
    const lock = await context.api.appLockAction({ action: "status", passcode: null, timeoutMinutes: null });
    if (lock.locked) return "locked";
    await loadSession({ context });
    return "ok";
  } catch (error) {
    if (error instanceof CoreRefusal && error.code === "denied") return "locked";
    if (error instanceof CoreRefusal && error.code === "not_enrolled") return "not_enrolled";
    throw error;
  }
}

const rootRoute = createRootRouteWithContext<RouterContext>()({
  // Outside the shell nothing else gives the page a main landmark.
  errorComponent: (props) => (
    <main id="main" className="px-4 py-5 md:px-6">
      <ErrorScreen {...props} />
    </main>
  ),
});

const lockedRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "locked",
  beforeLoad: async ({ context }) => {
    const status = await context.api.appLockAction({ action: "status", passcode: null, timeoutMinutes: null });
    if (!status.locked) throw redirect({ to: "/" });
  },
  component: () => (
    <BareShell>
      <LockScreen />
    </BareShell>
  ),
});

const appRoute = createRoute({
  getParentRoute: () => rootRoute,
  id: "app",
  beforeLoad: async ({ context }) => {
    const gate = await sessionGate(context);
    if (gate === "locked") throw redirect({ to: "/locked" });
    if (gate === "not_enrolled") throw redirect({ to: "/enrol" });
  },
  component: Shell,
});

const enrolRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "enrol",
  beforeLoad: async ({ context }) => {
    const gate = await sessionGate(context);
    if (gate === "locked") throw redirect({ to: "/locked" });
    if (gate === "ok") throw redirect({ to: "/" });
  },
  component: () => (
    <BareShell>
      <Suspense fallback={<ScreenLoading />}>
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
  component: () => <NoTenderScreen home={SCREENS_BY_ROLE[useSession().role][0]} />,
});

const organisationRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "organisation",
  beforeLoad: async ({ context }) => {
    const session = await loadSession({ context });
    if (!RUNS_THE_BID.includes(session.role)) throw redirect({ to: "/" });
  },
  component: () => <OrganisationScreen home={SCREENS_BY_ROLE[useSession().role][0]} />,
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
  function Opened({ tenderId }: { tenderId: TenderId }) {
    const { t } = useTranslation();
    const label: (typeof SCREEN_LABEL)[Screen] = SCREEN_LABEL[path];
    useArrival(t(label));
    return <Component tenderId={tenderId} />;
  }
  const route = createRoute({
    getParentRoute: () => tenderRoute,
    path,
    beforeLoad: async ({ context }) => {
      const session = await loadSession({ context });
      if (!SCREENS_BY_ROLE[session.role].includes(path)) throw redirect({ to: "/" });
    },
    component: function ScreenRoute() {
      const { tenderId } = tenderRoute.useParams();
      // Another tender is another screen: nothing typed for one may stay on show for the next.
      return <Opened key={tenderId} tenderId={tenderId} />;
    },
  });
  return route;
}

const routeTree = rootRoute.addChildren([
  lockedRoute,
  enrolRoute,
  appRoute.addChildren([
    indexRoute,
    organisationRoute,
    tenderRoute.addChildren([
      screenRoute("desk", DeskScreen),
      screenRoute("my-section", SectionWorkspaceScreen),
      screenRoute("readiness", ReadinessScreen),
      screenRoute("final-polish", FinalPolishScreen),
      screenRoute("alerts", AlertsScreen),
      screenRoute("operations", OperationsScreen),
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
