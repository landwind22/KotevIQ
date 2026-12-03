import type { ComponentProps } from "react";

export function Button(props: Omit<ComponentProps<"button">, "className">) {
  return (
    <button
      type="button"
      {...props}
      className="inline-flex min-h-8 items-center gap-1.5 rounded-sm border border-rule-strong bg-sheet px-3 text-left text-sm hover:bg-paper disabled:cursor-not-allowed disabled:opacity-60 aria-pressed:bg-ink aria-pressed:text-sheet"
    />
  );
}
