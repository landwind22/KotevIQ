import { useQuery } from "@tanstack/react-query";
import { type ErrorComponentProps, Link, Outlet, useRouter } from "@tanstack/react-router";
import { Suspense, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ContractError } from "../bindings/api";
import { useApi, useSession } from "../shared/core";
import { asLanguage, formatClock, zoneCity } from "../shared/i18n/format";
import { APPROVED_PRIVACY_WORDING } from "../shared/privacy";
import { SCREEN_LABEL, SCREENS_BY_ROLE } from "./screens";

function SyncIndicator() {
  const { t, i18n } = useTranslation();
  const api = useApi();
  const session = useSession();
  const { data } = useQuery({ queryKey: ["sync"], queryFn: () => api.syncStatus(), refetchInterval: 30_000 });
  if (!data) return null;
  const lng = asLanguage(i18n.language);
  return (
    <p className="text-ink-2 text-sm">
      {!data.online && <span className="mr-3 font-semibold text-mid">{t("header.offline")}</span>}
      {data.last_synced_at === null
        ? t("header.neverSynced")
        : t("header.lastSynced", {
            time: formatClock(data.last_synced_at, session.time_zone, lng),
            city: zoneCity(session.time_zone),
          })}
    </p>
  );
}

function LanguageSelect() {
  const { t, i18n } = useTranslation();
  useEffect(() => {
    document.documentElement.lang = asLanguage(i18n.language);
  }, [i18n.language]);
  return (
    <label className="flex items-center gap-2 text-sm">
      {t("header.language")}
      <select
        value={asLanguage(i18n.language)}
        onChange={(e) => i18n.changeLanguage(asLanguage(e.target.value))}
        className="min-h-8 rounded-sm border border-rule-strong bg-sheet px-2"
      >
        <option value="en" lang="en">
          English
        </option>
        <option value="fr" lang="fr">
          Français
        </option>
      </select>
    </label>
  );
}

const THEME_KEY = "kotev.theme";

function initialDark(): boolean {
  try {
    const saved = localStorage.getItem(THEME_KEY);
    if (saved !== null) return saved === "dark";
  } catch {
    // Storage can be unavailable; the system preference still applies.
  }
  return window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false;
}

function ThemeToggle() {
  const { t } = useTranslation();
  const [dark, setDark] = useState(initialDark);
  useEffect(() => {
    document.documentElement.dataset.theme = dark ? "dark" : "light";
    try {
      localStorage.setItem(THEME_KEY, dark ? "dark" : "light");
    } catch {
      // Not remembering the choice is harmless.
    }
  }, [dark]);
  return (
    <button
      type="button"
      aria-pressed={dark}
      onClick={() => setDark(!dark)}
      className="min-h-8 rounded-sm border border-rule-strong bg-sheet px-3 text-sm hover:bg-paper aria-pressed:bg-ink aria-pressed:text-sheet"
    >
      {t("header.theme")}
    </button>
  );
}

function Nav() {
  const { t } = useTranslation();
  const session = useSession();
  const tenderId = session.current_tender_id;
  return (
    <nav aria-label={t("app.screens")} className="flex flex-col gap-6 border-rule-strong border-r bg-sheet px-3 py-4">
      <p className="px-2 font-bold text-lg tracking-tight">{t("app.name")}</p>
      {tenderId !== null && (
        <ul className="flex flex-col gap-0.5">
          {SCREENS_BY_ROLE[session.role].map((screen) => (
            <li key={screen}>
              <Link
                to={`/tenders/$tenderId/${screen}`}
                params={{ tenderId }}
                className="block min-h-8 rounded-sm px-2 py-1.5 text-sm hover:bg-paper aria-[current=page]:bg-ink aria-[current=page]:font-semibold aria-[current=page]:text-sheet"
              >
                {t(SCREEN_LABEL[screen])}
              </Link>
            </li>
          ))}
        </ul>
      )}
      <p className="mt-auto px-2 text-ink-2 text-xs">
        {t("header.signedIn", { person: session.person, role: t(`role.${session.role}`) })}
      </p>
    </nav>
  );
}

export function Shell() {
  const { t } = useTranslation();
  return (
    <div className="grid min-h-screen grid-cols-[13rem_1fr]">
      <a
        href="#main"
        className="sr-only focus:not-sr-only focus:absolute focus:top-2 focus:left-2 focus:z-10 focus:bg-sheet focus:p-2"
      >
        {t("app.skip")}
      </a>
      <Nav />
      <div className="flex min-w-0 flex-col">
        <header className="flex flex-wrap items-center justify-end gap-x-5 gap-y-2 border-rule-strong border-b bg-sheet px-6 py-2">
          <SyncIndicator />
          <LanguageSelect />
          <ThemeToggle />
        </header>
        <main id="main" tabIndex={-1} className="flex-1 px-6 py-5 focus:outline-none">
          <Suspense fallback={null}>
            <Outlet />
          </Suspense>
        </main>
        <footer className="border-rule-strong border-t px-6 py-2 text-ink-2 text-xs">
          <p lang="en">{APPROVED_PRIVACY_WORDING}</p>
        </footer>
      </div>
    </div>
  );
}

export function NoTender() {
  const { t } = useTranslation();
  return (
    <section aria-labelledby="no-tender" className="flex flex-col gap-2">
      <h1 id="no-tender" className="font-semibold text-2xl">
        {t("noTender.title")}
      </h1>
      <p className="text-ink-2">{t("noTender.body")}</p>
    </section>
  );
}

export function ErrorScreen({ error }: ErrorComponentProps) {
  const { t } = useTranslation();
  const router = useRouter();
  return (
    <section aria-labelledby="error-title" className="flex flex-col items-start gap-3">
      <h1 id="error-title" className="font-semibold text-2xl">
        {t("error.title")}
      </h1>
      <p className="max-w-prose">{error instanceof ContractError ? t("error.contract") : t("error.generic")}</p>
      <button
        type="button"
        onClick={() => router.invalidate()}
        className="min-h-8 rounded-sm border border-rule-strong bg-sheet px-3"
      >
        {t("error.retry")}
      </button>
    </section>
  );
}
