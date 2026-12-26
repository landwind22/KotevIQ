import { useRouter } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

const opened = new WeakSet<object>();

/**
 * What a browser does for a page load and not for a change of screen: names the window, starts at the
 * top, and puts the reader on the new heading. The first screen is a page load, so it is left alone.
 */
export function useArrival(title: string) {
  const { t } = useTranslation();
  const router = useRouter();
  useEffect(() => {
    document.title = `${title} - ${t("app.name")}`;
  }, [title, t]);
  useEffect(() => {
    if (!opened.has(router)) {
      opened.add(router);
      return;
    }
    const heading = document.querySelector<HTMLElement>("main h1");
    if (heading === null) return;
    document.documentElement.scrollTop = 0;
    heading.tabIndex = -1;
    heading.focus({ preventScroll: true });
  }, [router]);
}

const SLOW_MS = 400;

/** Says that a screen is coming, once it has taken long enough to be noticed. */
export function ScreenLoading() {
  const { t } = useTranslation();
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setSlow(true), SLOW_MS);
    return () => clearTimeout(timer);
  }, []);
  return (
    <p role="status" className="text-ink-2 text-sm">
      {slow && t("app.loading")}
    </p>
  );
}
