import type { ReactNode } from "react";

export const TH_CLASS = "px-2 py-2.5 font-medium first:pl-2 last:pr-2";
export const TD_CLASS = "px-2 py-2.5 first:pl-2 last:pr-2";
export const ROW_TH_CLASS = "px-2 py-2.5 text-left font-semibold first:pl-2 last:pr-2";

/**
 * Scrollable table frame with outer bleed padding (`p-1.5 -m-1.5`) so 3px+2px `:focus-visible`
 * rings on edge buttons are never clipped by `overflow-x-auto` (WCAG 2.4.11 & 1.4.10).
 */
export function DataTable({ caption, children }: { caption?: string; children: ReactNode }) {
  return (
    <div className="-m-1.5 overflow-x-auto p-1.5">
      <table className="w-full border-collapse text-left text-sm">
        {caption && <caption className="sr-only">{caption}</caption>}
        {children}
      </table>
    </div>
  );
}
