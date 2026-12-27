import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { asLanguage, formatCount } from "../i18n/format";
import { Button } from "./button";

export interface FirstRows<T> {
  rows: T[];
  total: number;
  step: number;
  show: (count: number) => void;
}

/**
 * The first rows of a list that can hold hundreds. Another `filter` starts from the top again, and
 * `atLeast` keeps a row on show that something else points at.
 */
export function useFirstRows<T>(
  all: readonly T[],
  { filter = "", step = 25, atLeast = 0 }: { filter?: string; step?: number; atLeast?: number } = {},
): FirstRows<T> {
  const [shown, setShown] = useState({ filter, count: step });
  const count = Math.max(shown.filter === filter ? shown.count : step, atLeast);
  return { rows: all.slice(0, count), total: all.length, step, show: (next) => setShown({ filter, count: next }) };
}

/** How much of the list is on show, and buttons for the rest. */
export function MoreRows({ list }: { list: FirstRows<unknown> }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const count = useRef<HTMLParagraphElement>(null);
  const { step, total } = list;
  const shown = list.rows.length;
  const left = total - shown;
  if (total <= step) return null;
  const show = (next: number) => {
    list.show(next);
    // The buttons go away with the last rows, and the focus must not fall back to the top of the page.
    if (next >= total) count.current?.focus();
  };
  return (
    <div className="flex flex-wrap items-center gap-3 print:hidden">
      <p ref={count} tabIndex={-1} role="status" className="text-ink-2 text-sm">
        {t("list.shown", { shown: formatCount(shown, lng), total: formatCount(total, lng) })}
      </p>
      {left > 0 && (
        <Button onClick={() => show(shown + step)}>
          {t("list.more", { n: formatCount(Math.min(step, left), lng) })}
        </Button>
      )}
      {left > step && <Button onClick={() => show(total)}>{t("list.all")}</Button>}
    </div>
  );
}
