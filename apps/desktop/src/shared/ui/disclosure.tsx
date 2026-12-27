import { type ReactNode, useState } from "react";

/**
 * One task of a panel, closed until someone needs it. Its content loads the first time it opens and then
 * stays, so closing it by accident loses nothing that was typed or shown.
 */
export function Disclosure({ title, children }: { title: string; children: ReactNode }) {
  const [opened, setOpened] = useState(false);
  return (
    <details
      className="border-rule border-b last:border-b-0"
      onToggle={(event) => {
        if (event.currentTarget.open) setOpened(true);
      }}
    >
      <summary className="min-h-[var(--control-min-h)] cursor-pointer content-center font-semibold text-sm">
        <h3 className="inline">{title}</h3>
      </summary>
      {opened && <div className="flex flex-col gap-3 pt-1 pb-4">{children}</div>}
    </details>
  );
}
