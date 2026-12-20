import { type ReactNode, useId } from "react";

const PANEL_HEADING_CLASS = "font-semibold text-lg leading-[1.33] tracking-[-0.012em]";

export function Panel({
  id,
  tabIndex,
  title,
  subtitle,
  headerAction,
  busy,
  children,
}: {
  id?: string;
  tabIndex?: number;
  title: ReactNode;
  subtitle?: ReactNode;
  headerAction?: ReactNode;
  busy?: boolean;
  children: ReactNode;
}) {
  const headingId = useId();
  return (
    <section
      id={id}
      tabIndex={tabIndex}
      aria-labelledby={headingId}
      aria-busy={busy}
      className="flex min-w-0 scroll-mt-4 flex-col gap-[var(--panel-gap)] border border-rule-strong bg-sheet p-[var(--panel-pad)]"
    >
      {headerAction || subtitle ? (
        <div className="flex flex-wrap items-end justify-between gap-3">
          <div>
            <h2 id={headingId} className={PANEL_HEADING_CLASS}>
              {title}
            </h2>
            {subtitle && <p className="text-ink-2 text-xs">{subtitle}</p>}
          </div>
          {headerAction}
        </div>
      ) : (
        <h2 id={headingId} className={PANEL_HEADING_CLASS}>
          {title}
        </h2>
      )}
      {children}
    </section>
  );
}
