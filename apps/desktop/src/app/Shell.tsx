import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  type ErrorComponentProps,
  Link,
  Outlet,
  useLocation,
  useNavigate,
  useParams,
  useRouter,
} from "@tanstack/react-router";
import { type FormEvent, type ReactNode, Suspense, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ContractError, CoreRefusal, isClockOff, isDenied } from "../bindings/api";
import type { PersonaId, ScenarioId } from "../bindings/sample-scenarios";
import { CodeSymbols, type TenderId } from "../bindings/schema";
import { ScreenLoading, useArrival } from "../shared/arrival";
import { useApi, useNow, useSampleController, useSession } from "../shared/core";
import { rememberLanguage } from "../shared/i18n";
import { asLanguage, formatCount, formatDaysAgo, formatRecent, zoneCity } from "../shared/i18n/format";
import { APPROVED_PRIVACY_WORDING } from "../shared/privacy";
import { showReply } from "../shared/reply";
import { Button } from "../shared/ui/button";
import { CodeInput, Field, FileInput, SelectInput, TextInput } from "../shared/ui/field";
import { AlertIcon, BlockedIcon, LockIcon } from "../shared/ui/icons";
import { InlineAlert, StatusRegion } from "../shared/ui/notice";
import { LibraryUpdateNotice, ReferenceLibrary } from "./ReferenceLibrary";
import { RUNS_THE_BID, SCREEN_LABEL, SCREENS_BY_ROLE } from "./screens";
import { DiagnosticLog, UpdateNotice, Updates } from "./ThisPcTools";

const STALE_AFTER = 24 * 3_600_000;

function SyncIndicator() {
  const { t, i18n } = useTranslation();
  const api = useApi();
  const session = useSession();
  const now = useNow();
  const queryClient = useQueryClient();
  const [syncNotice, setSyncNotice] = useState<string | null>(null);
  const [syncError, setSyncError] = useState<string | null>(null);
  const { data } = useQuery({ queryKey: ["sync"], queryFn: () => api.syncStatus(), refetchInterval: 30_000 });
  const syncMutation = useMutation({
    mutationFn: () => api.syncWorkpack(),
    onSuccess: async (result) => {
      // The upload of this PC, or the changes of one tender, can stop although the place can be reached.
      const pass = result.sync.last_pass;
      const isCutShort = !result.offline && pass !== null && pass.sync_end !== "finished";
      const isForTheClock = pass?.failure?.code === "clock_off";
      setSyncError(isCutShort ? t(isForTheClock ? "header.syncClockOff" : "header.syncFailed") : null);
      await showReply(queryClient, ["sync"], result.sync);
      // A pull can change any screen, so every reply but this one is read again.
      void queryClient.invalidateQueries({ predicate: (query) => query.queryKey[0] !== "sync" });
      setSyncNotice(
        isCutShort
          ? null
          : result.offline
            ? t("header.syncOffline")
            : t("header.syncDone", {
                pushed: formatCount(result.pushed_objects, asLanguage(i18n.language)),
                events: formatCount(result.pulled_events, asLanguage(i18n.language)),
                sections: formatCount(result.pulled_sections, asLanguage(i18n.language)),
              }),
      );
    },
    onError: (error) => {
      setSyncNotice(null);
      setSyncError(t(isClockOff(error) ? "header.syncClockOff" : "header.syncFailed"));
    },
  });
  const lng = asLanguage(i18n.language);
  const zone = session.time_zone;
  const at = data?.last_synced_at ?? null;
  const stale = data !== undefined && (at === null || now - at > STALE_AFTER);
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-ink-2 text-sm">
      <p role="status" className="flex flex-wrap items-center gap-x-3 gap-y-1">
        {data && !data.online && (
          <span className="inline-flex items-center gap-1 font-semibold text-mid">
            <AlertIcon />
            {t("header.offline")}
          </span>
        )}
        {stale && (
          <span className="inline-flex items-center gap-1 font-semibold text-mid">
            <AlertIcon />
            {t("header.stale")}
          </span>
        )}
        {data && (
          <span>
            {at === null
              ? t("header.neverSynced")
              : t(stale ? "header.lastSyncedAgo" : "header.lastSynced", {
                  time: formatRecent(at, now, zone, lng),
                  city: zoneCity(zone, lng),
                  age: formatDaysAgo(at, now, lng),
                })}
          </span>
        )}
        {data !== undefined && data.unsent > 0 && (
          <span>{t("header.unsent", { n: formatCount(data.unsent, lng) })}</span>
        )}
        {syncNotice && <span className="font-medium text-ink text-xs">{syncNotice}</span>}
        {syncError && <span className="font-medium text-nogo text-xs">{syncError}</span>}
      </p>
      <Button type="button" disabled={syncMutation.isPending} onClick={() => syncMutation.mutate()}>
        {syncMutation.isPending ? t("header.syncing") : t("header.syncNow")}
      </Button>
    </div>
  );
}

/** Surfaces N-19 clock skew, N-17 contested sync, unchecked succession, or last pass failure. */
function SyncIntegrityBanner() {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const { data } = useQuery({ queryKey: ["sync"], queryFn: () => api.syncStatus(), refetchInterval: 30_000 });
  const pass = data?.last_pass;
  if (!pass) return null;
  const alerts: string[] = [];
  const isRefusedForTheClock = pass.failure?.code === "clock_off";
  if (isRefusedForTheClock) alerts.push(t("header.syncAlert.clockOff"));
  else if (pass.n_19) alerts.push(t("header.syncAlert.n19"));
  if (pass.n_17 && !pass.left_out && pass.sync_end === "out_of_reach") alerts.push(t("header.syncAlert.outOfReach"));
  if (pass.left_out) {
    alerts.push(
      pass.n_17_objects.length > 0
        ? t("header.syncAlert.n17Named", { objects: pass.n_17_objects.join(", ") })
        : t("header.syncAlert.n17"),
    );
  }
  if (pass.from_a_newer_app > 0) {
    alerts.push(t("header.syncAlert.newerApp", { n: formatCount(pass.from_a_newer_app, lng) }));
  }
  if (pass.succession_unchecked > 0) {
    alerts.push(t("header.syncAlert.succession", { n: formatCount(pass.succession_unchecked, lng) }));
  }
  if (pass.failure !== null && !isRefusedForTheClock) {
    alerts.push(t("header.syncAlert.failure", { code: pass.failure.code }));
  }
  if (pass.reminders_failure !== null) {
    alerts.push(t("header.syncAlert.remindersFailure", { code: pass.reminders_failure.code }));
  }
  if (alerts.length === 0) return null;
  return (
    <div
      role="alert"
      aria-label={t("header.syncAlert.label")}
      className="flex flex-wrap items-center gap-x-5 gap-y-1 border-nogo border-b-2 bg-nogo-wash px-4 py-2 md:px-6 text-ink text-sm"
    >
      {alerts.map((message) => (
        <p key={message} className="inline-flex items-center gap-1.5 font-medium">
          {pass.n_19 || pass.n_17 ? <BlockedIcon /> : <AlertIcon />}
          <span>{message}</span>
        </p>
      ))}
    </div>
  );
}

/** Sample-mode-only scenario and persona bar. Absent when `sample` is null (all shell builds). */
function SampleBar() {
  const { t } = useTranslation();
  const sample = useSampleController();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const router = useRouter();
  const [, setTick] = useState(0);
  const scenarioId = useId();
  const personaId = useId();

  useEffect(() => {
    if (!sample) return;
    return sample.subscribe(() => setTick((n) => n + 1));
  }, [sample]);

  if (!sample) return null;

  const reloadRoute = async () => {
    queryClient.removeQueries({ type: "inactive" });
    queryClient.removeQueries({ queryKey: ["session"] });
    await navigate({ to: "/" });
    queryClient.removeQueries({ type: "inactive" });
    await router.invalidate();
    await queryClient.refetchQueries({ type: "active" });
  };

  return (
    <section
      aria-label={t("sample.region")}
      className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 border-rule-strong border-b bg-paper px-4 py-2 text-xs md:px-6 print:hidden"
    >
      <span className="inline-flex items-center gap-1.5 rounded-sm border border-rule-strong bg-sheet px-2 py-0.5 font-semibold text-ink">
        {t("sample.badge")}
      </span>
      <div className="flex min-w-0 max-w-full flex-wrap items-center gap-x-4 gap-y-2">
        <div className="flex min-w-0 max-w-full items-center gap-2">
          <label htmlFor={scenarioId} className="font-medium text-ink-2">
            {t("sample.scenario")}
          </label>
          <SelectInput
            id={scenarioId}
            surface="paper"
            value={sample.scenario}
            onChange={(e) => {
              sample.setScenario(e.target.value as ScenarioId);
              void reloadRoute();
            }}
          >
            {sample.scenarios.map((sc) => (
              <option key={sc} value={sc}>
                {t(`sample.scenarios.${sc}`)}
              </option>
            ))}
          </SelectInput>
        </div>
        <div className="flex min-w-0 max-w-full items-center gap-2">
          <label htmlFor={personaId} className="font-medium text-ink-2">
            {t("sample.persona")}
          </label>
          <SelectInput
            id={personaId}
            surface="paper"
            value={sample.persona}
            onChange={(e) => {
              sample.setPersona(e.target.value as PersonaId);
              void reloadRoute();
            }}
          >
            {sample.personas.map((p) => (
              <option key={p.id} value={p.id}>
                {p.role === null
                  ? t("sample.unenrolled")
                  : p.department
                    ? `${p.person} — ${t(`department.${p.department}`)}`
                    : `${p.person} — ${t(`role.${p.role}`)}`}
              </option>
            ))}
          </SelectInput>
        </div>
        <Button
          onClick={() => {
            sample.reset();
            void reloadRoute();
          }}
        >
          {t("sample.reset")}
        </Button>
      </div>
    </section>
  );
}

function LanguageSelect() {
  const { t, i18n } = useTranslation();
  const langId = useId();
  useEffect(() => {
    document.documentElement.lang = asLanguage(i18n.language);
  }, [i18n.language]);
  return (
    <div className="flex items-center gap-2 text-xs">
      <label htmlFor={langId} className="font-medium text-ink-2">
        {t("header.language")}
      </label>
      <SelectInput
        id={langId}
        surface="sheet"
        value={asLanguage(i18n.language)}
        onChange={(e) => {
          const next = asLanguage(e.target.value);
          rememberLanguage(next);
          void i18n.changeLanguage(next);
        }}
      >
        <option value="en" lang="en">
          English
        </option>
        <option value="fr" lang="fr">
          Français
        </option>
      </SelectInput>
    </div>
  );
}

const THEME_KEY = "kotev.theme";
type Theme = "light" | "dark";

function savedTheme(): Theme | null {
  try {
    const saved = localStorage.getItem(THEME_KEY);
    return saved === "dark" || saved === "light" ? saved : null;
  } catch {
    return null;
  }
}

/** Follows the operating system until the person picks a theme; only a click is remembered. */
function ThemeToggle() {
  const { t } = useTranslation();
  const [choice, setChoice] = useState(savedTheme);
  const [systemDark, setSystemDark] = useState(() => window.matchMedia?.("(prefers-color-scheme: dark)").matches);
  useEffect(() => {
    const media = window.matchMedia?.("(prefers-color-scheme: dark)");
    const follow = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    media?.addEventListener("change", follow);
    return () => media?.removeEventListener("change", follow);
  }, []);
  useEffect(() => {
    if (choice === null) delete document.documentElement.dataset.theme;
    else document.documentElement.dataset.theme = choice;
  }, [choice]);
  const dark = choice === null ? systemDark === true : choice === "dark";
  const pick = () => {
    const next: Theme = dark ? "light" : "dark";
    setChoice(next);
    try {
      localStorage.setItem(THEME_KEY, next);
    } catch {}
  };
  return (
    <Button aria-pressed={dark} onClick={pick}>
      {t("header.theme")}
    </Button>
  );
}

const NAV_LINK_CLASS =
  "flex min-h-[var(--control-min-h)] items-center rounded-sm px-2.5 py-1.5 text-sm hover:bg-paper aria-[current=page]:bg-ink aria-[current=page]:font-semibold aria-[current=page]:text-sheet aria-[current=page]:forced-color-adjust-none";

function Nav() {
  const { t } = useTranslation();
  const api = useApi();
  const session = useSession();
  const navigate = useNavigate();
  const wpSelectId = useId();
  const { data: overview } = useQuery({ queryKey: ["workpacks"], queryFn: () => api.listWorkpacks() });
  // The session names the newest tender, which is not always the one that is open.
  const open = useParams({ strict: false, select: (params) => params.tenderId });
  const tenderId = open ?? session.current_tender_id;
  const workpacks = overview?.workpacks ?? [];
  const defaultScreen = SCREENS_BY_ROLE[session.role][0];
  const ownsSection = (workpacks.find((wp) => wp.tender_id === tenderId)?.my_departments.length ?? 0) > 0;
  const screens = SCREENS_BY_ROLE[session.role].filter(
    (screen) => screen !== "my-section" || screen === defaultScreen || ownsSection,
  );
  const seesOrganisation = RUNS_THE_BID.includes(session.role);
  const [nextTender, setNextTender] = useState<TenderId | null>(null);
  const links = useRef<HTMLUListElement>(null);
  const pathname = useLocation({ select: (location) => location.pathname });
  // biome-ignore lint/correctness/useExhaustiveDependencies: the current link moves when the path does.
  useEffect(() => {
    links.current?.querySelector('[aria-current="page"]')?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [pathname]);
  return (
    <nav
      aria-label={t("app.screens")}
      className="flex flex-wrap items-center gap-x-6 gap-y-2 border-rule-strong border-b bg-sheet px-3 py-2 md:sticky md:top-0 md:h-dvh md:flex-col md:flex-nowrap md:items-stretch md:gap-6 md:self-start md:overflow-y-auto md:border-r md:border-b-0 md:py-4 print:hidden"
    >
      <p className="px-2 font-semibold text-lg tracking-tight">{t("app.name")}</p>
      {workpacks.length > 1 && tenderId !== null && (
        <form
          className="flex min-w-0 flex-col gap-1 px-2 text-xs"
          onSubmit={(event) => {
            event.preventDefault();
            if (nextTender === null) return;
            void navigate({ to: `/tenders/$tenderId/${defaultScreen}`, params: { tenderId: nextTender } });
            setNextTender(null);
          }}
        >
          <label htmlFor={wpSelectId} className="font-medium text-ink-2">
            {t("header.workpackLabel")}
          </label>
          <SelectInput
            id={wpSelectId}
            surface="sheet"
            value={nextTender ?? tenderId}
            onChange={(e) => setNextTender(e.target.value as TenderId)}
          >
            {workpacks.map((wp) => (
              <option key={wp.tender_id} value={wp.tender_id}>
                {wp.title}
              </option>
            ))}
          </SelectInput>
          {nextTender !== null && nextTender !== tenderId && <Button type="submit">{t("workpack.openButton")}</Button>}
        </form>
      )}
      {(tenderId !== null || seesOrganisation) && (
        <ul
          ref={links}
          className="order-1 flex w-full flex-wrap gap-1 md:order-none md:w-auto md:flex-col md:flex-nowrap"
        >
          {tenderId !== null &&
            screens.map((screen) => (
              <li key={screen} className="shrink-0">
                <Link to={`/tenders/$tenderId/${screen}`} params={{ tenderId }} className={NAV_LINK_CLASS}>
                  {t(SCREEN_LABEL[screen])}
                </Link>
              </li>
            ))}
          {seesOrganisation && (
            <li className="shrink-0">
              <Link to="/organisation" className={NAV_LINK_CLASS}>
                {t("nav.organisation")}
              </Link>
            </li>
          )}
        </ul>
      )}
      <p className="ml-auto px-2 text-ink-2 text-xs md:mt-auto md:ml-0">
        {t("header.signedIn", { person: session.person, role: t(`role.${session.role}`) })}
      </p>
    </nav>
  );
}

export function Shell() {
  const { t } = useTranslation();
  return (
    <div className="grid min-h-dvh grid-cols-[minmax(0,1fr)] grid-rows-[auto_1fr] md:grid-cols-[var(--shell-rail-w)_1fr] md:grid-rows-none print:block">
      <a
        href="#main"
        className="sr-only focus:not-sr-only focus:absolute focus:top-2 focus:left-2 focus:z-[var(--z-skip)] focus:bg-sheet focus:p-2"
      >
        {t("app.skip")}
      </a>
      <Nav />
      <div className="flex min-w-0 flex-col">
        <SampleBar />
        <header className="flex flex-wrap items-center justify-end gap-x-5 gap-y-2 border-rule-strong border-b bg-sheet px-4 py-2 md:px-6 print:hidden">
          <PinnedAuthorityCode />
          <SyncIndicator />
          <LanguageSelect />
          <ThemeToggle />
        </header>
        <SyncIntegrityBanner />
        <UpdateNotice />
        <LibraryUpdateNotice />
        <main id="main" tabIndex={-1} className="flex-1 px-4 py-5 focus:outline-none md:px-6">
          <div className="mx-auto w-full max-w-[var(--shell-max-w)]">
            <Suspense fallback={<ScreenLoading />}>
              <Outlet />
            </Suspense>
          </div>
        </main>
        <ThisPc />
        <footer className="border-rule-strong border-t px-4 py-2 text-ink-2 text-xs md:px-6">
          <p lang="en" className="max-w-[var(--prose-measure)]">
            {APPROVED_PRIVACY_WORDING}
          </p>
        </footer>
      </div>
    </div>
  );
}

/** What an administrator does to this PC once in its life. It sits below every screen's work, not above it. */
function ThisPc() {
  const { t } = useTranslation();
  const headingId = useId();
  return (
    <section
      aria-labelledby={headingId}
      className="border-rule-strong border-t bg-sheet px-4 py-2 md:px-6 print:hidden"
    >
      <h2 id={headingId} className="font-medium text-ink-2 text-xs">
        {t("header.thisPc")}
      </h2>
      <Maintenance title={t("update.title")}>
        <Updates />
      </Maintenance>
      <Maintenance title={t("diagnostics.title")}>
        <DiagnosticLog />
      </Maintenance>
      <Maintenance title={t("library.title")}>
        <ReferenceLibrary />
      </Maintenance>
      <RepinForm />
      <WipeHeritageIndex />
      <DestroyLocalData />
    </section>
  );
}

function Maintenance({ title, children }: { title: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  return (
    <details className="border-rule border-b last:border-b-0" onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary className="min-h-[var(--control-min-h)] cursor-pointer content-center font-semibold text-sm">
        {title}
      </summary>
      {open && <div className="pt-1 pb-3">{children}</div>}
    </details>
  );
}

function PinnedAuthorityCode() {
  const { t } = useTranslation();
  const api = useApi();
  const { data } = useQuery({ queryKey: ["pinned-authority-code"], queryFn: () => api.pinnedAuthorityCode() });
  if (!data) return null;
  return <p className="mr-auto font-mono text-xs">{t("header.pinnedCode", { code: data })}</p>;
}

function WipeHeritageIndex() {
  const { t } = useTranslation();
  const api = useApi();
  const [confirm, setConfirm] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const refusalId = useId();
  const queryClient = useQueryClient();
  const wipe = useMutation({
    mutationFn: () => api.wipeHeritageIndex(),
    onSuccess: () => {
      setErrorMsg(null);
      setNotice(t("workspace.wipeNotice"));
      void queryClient.invalidateQueries({ queryKey: ["heritage-search"] });
      // Both show passages of the indexed files.
      for (const queryKey of [["final-polish"], ["change-trace"]]) void queryClient.resetQueries({ queryKey });
    },
    onError: () => {
      setNotice(null);
      setErrorMsg(t("workspace.wipeFailed"));
    },
  });
  return (
    <Maintenance title={t("workspace.wipeIndex")}>
      <form
        className="flex flex-wrap items-end gap-3"
        aria-label={t("workspace.wipeIndex")}
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          if (confirm.trim() !== "WIPE") {
            setNotice(null);
            setErrorMsg(t("workspace.wipeRefused"));
            return;
          }
          wipe.mutate();
        }}
      >
        <Field
          label={t("workspace.wipeConfirmLabel")}
          refusedBy={errorMsg === t("workspace.wipeRefused") ? refusalId : undefined}
        >
          <CodeInput value={confirm} onChange={(event) => setConfirm(event.target.value)} />
        </Field>
        <Button type="submit" disabled={wipe.isPending}>
          {t("workspace.wipeIndex")}
        </Button>
        <StatusRegion message={notice} />
        <InlineAlert id={refusalId} message={errorMsg} />
      </form>
    </Maintenance>
  );
}

function DestroyLocalData() {
  const { t, i18n } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const { data: sync, isError } = useQuery({ queryKey: ["sync"], queryFn: () => api.syncStatus() });
  // Null until the count is there. The warning below says what goes to the core, so nobody agrees to a loss unseen.
  const unsent = isError ? null : (sync?.unsent ?? null);
  const [confirm, setConfirm] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const destroy = useMutation({
    mutationFn: () => api.destroyLocalData({ confirm: confirm.trim(), told: unsent }),
    onSuccess: () => {
      setErrorMsg(null);
      setNotice(t("header.destroyNotice"));
    },
    onError: (error) => {
      setNotice(null);
      const isMore = error instanceof CoreRefusal && error.code === "conflict";
      setErrorMsg(t(isMore ? "header.destroyMore" : "header.destroyFailed"));
      void queryClient.invalidateQueries({ queryKey: ["sync"] });
    },
  });
  return (
    <Maintenance title={t("header.destroyTitle")}>
      {unsent !== 0 && (
        <p className="flex max-w-[var(--prose-measure)] items-start gap-1.5 font-medium text-nogo text-sm">
          <AlertIcon />
          <span>
            {unsent === null
              ? t("header.destroyUnknown")
              : t("header.destroyLoses", { n: formatCount(unsent, asLanguage(i18n.language)) })}
          </span>
        </p>
      )}
      <form
        className="flex flex-wrap items-end gap-3"
        aria-label={t("header.destroyTitle")}
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          destroy.mutate();
        }}
      >
        <Field label={t("header.destroyConfirmLabel")}>
          <CodeInput value={confirm} onChange={(event) => setConfirm(event.target.value)} />
        </Field>
        <Button type="submit" disabled={destroy.isPending}>
          {t("header.destroyButton")}
        </Button>
        <StatusRegion message={notice} />
        <InlineAlert message={errorMsg} />
      </form>
    </Maintenance>
  );
}

function RepinForm() {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const [file, setFile] = useState<File | null>(null);
  const [code, setCode] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const errorId = useId();
  const refusedBy = errorMsg === null ? undefined : errorId;
  const pin = useMutation({
    mutationFn: api.confirmRepin,
    onSuccess: () => {
      setErrorMsg(null);
      setNotice(t("header.repinNotice"));
      void queryClient.invalidateQueries({ queryKey: ["session"] });
    },
    onError: () => {
      setNotice(null);
      setErrorMsg(t("header.repinFailed"));
    },
  });
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const symbols = CodeSymbols.safeParse(code);
    if (file === null || !symbols.success) {
      setNotice(null);
      setErrorMsg(t("header.repinFailed"));
      return;
    }
    pin.mutate({ directory: await file.arrayBuffer(), fingerprintCode: symbols.data });
  };
  return (
    <Maintenance title={t("header.repinTitle")}>
      <form onSubmit={submit} className="flex flex-wrap items-end gap-3" aria-label={t("header.repinTitle")}>
        <Field label={t("header.repinDirectoryLabel")} refusedBy={refusedBy}>
          <FileInput onChange={(event) => setFile(event.target.files?.[0] ?? null)} />
        </Field>
        <Field label={t("header.repinCodeLabel")} refusedBy={refusedBy}>
          <CodeInput value={code} onChange={(event) => setCode(event.target.value)} />
        </Field>
        <Button type="submit" disabled={pin.isPending}>
          {t("header.repinButton")}
        </Button>
        <StatusRegion message={notice} />
        <InlineAlert id={errorId} message={errorMsg} />
      </form>
    </Maintenance>
  );
}

export function LockScreen() {
  const { t } = useTranslation();
  const api = useApi();
  const router = useRouter();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const headingId = useId();
  const [passcode, setPasscode] = useState("");
  const [feedback, setFeedback] = useState<string | null>(null);
  const feedbackId = useId();
  useArrival(t("lockScreen.title"));
  // Whatever route led here, no reply read and no share or passcode sent before the lock outlives it.
  useEffect(() => queryClient.clear(), [queryClient]);

  const unlockMutation = useMutation({
    mutationFn: (code: string) => api.appLockAction({ action: "unlock", passcode: code, timeoutMinutes: null }),
    onSuccess: async () => {
      setPasscode("");
      setFeedback(null);
      queryClient.clear();
      await navigate({ to: "/" });
      await router.invalidate();
    },
    onError: () => setFeedback(t("operations.lock.wrongPasscode")),
  });

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (passcode.length > 0) unlockMutation.mutate(passcode);
  };

  return (
    <section
      aria-labelledby={headingId}
      className="mx-auto flex max-w-md flex-col gap-[var(--panel-gap)] border border-rule-strong bg-sheet p-[var(--panel-pad)]"
    >
      <div className="flex items-center gap-2">
        <LockIcon />
        <h1 id={headingId} className="font-semibold text-2xl leading-tight">
          {t("lockScreen.title")}
        </h1>
      </div>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("lockScreen.body")}</p>
      <form onSubmit={handleSubmit} className="flex flex-col gap-3">
        <Field label={t("operations.lock.unlockLabel")} refusedBy={feedback === null ? undefined : feedbackId}>
          <TextInput
            type="password"
            autoComplete="current-password"
            value={passcode}
            onChange={(e) => setPasscode(e.target.value)}
            minLength={8}
            required
          />
        </Field>
        <div>
          <Button type="submit" disabled={unlockMutation.isPending}>
            {t("operations.lock.unlockButton")}
          </Button>
        </div>
      </form>
      <InlineAlert id={feedbackId} message={feedback} />
    </section>
  );
}

export function ErrorScreen({ error }: ErrorComponentProps) {
  const { t } = useTranslation();
  useArrival(t("error.title"));
  const router = useRouter();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const isLocked = isDenied(error);
  useEffect(() => {
    if (isLocked) {
      void queryClient.cancelQueries();
      void navigate({ to: "/locked", replace: true });
    }
  }, [isLocked, navigate, queryClient]);
  if (isLocked) return null;
  const retry = () => {
    void queryClient.resetQueries().then(() => router.invalidate());
  };
  return (
    <section aria-labelledby="error-title" className="flex flex-col items-start gap-3">
      <h1 id="error-title" className="font-semibold text-2xl leading-tight">
        {t("error.title")}
      </h1>
      <p className="max-w-[var(--prose-measure)] text-sm">
        {error instanceof ContractError ? t("error.contract") : t("error.generic")}
      </p>
      <Button onClick={retry}>{t("error.retry")}</Button>
    </section>
  );
}

export function BareShell({ children }: { children: ReactNode }) {
  const { t } = useTranslation();
  return (
    <div className="flex min-h-dvh flex-col">
      <a
        href="#main"
        className="sr-only focus:not-sr-only focus:absolute focus:top-2 focus:left-2 focus:z-[var(--z-skip)] focus:bg-sheet focus:p-2"
      >
        {t("app.skip")}
      </a>
      <SampleBar />
      <header className="flex flex-wrap items-center justify-between gap-x-5 gap-y-2 border-rule-strong border-b bg-sheet px-4 py-2 md:px-6 print:hidden">
        <p className="font-semibold text-lg tracking-tight">{t("app.name")}</p>
        <div className="flex flex-wrap items-center gap-x-5 gap-y-2">
          <LanguageSelect />
          <ThemeToggle />
        </div>
      </header>
      <main id="main" tabIndex={-1} className="flex-1 px-4 py-5 focus:outline-none md:px-6">
        <div className="mx-auto w-full max-w-[var(--shell-max-w)]">{children}</div>
      </main>
      <footer className="border-rule-strong border-t px-4 py-2 md:px-6 text-ink-2 text-xs print:hidden">
        <p lang="en" className="max-w-[var(--prose-measure)]">
          {APPROVED_PRIVACY_WORDING}
        </p>
      </footer>
    </div>
  );
}
