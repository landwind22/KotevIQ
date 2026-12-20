import type { ReactNode } from "react";

export interface ChipLook {
  icon: () => ReactNode;
  className: string;
}

export function Chip({
  look: { icon: Icon, className },
  wrap = false,
  children,
}: {
  look: ChipLook;
  wrap?: boolean;
  children: ReactNode;
}) {
  return (
    <span
      className={`inline-flex min-h-6 items-center gap-1.5 rounded-sm border px-2 font-semibold text-xs tracking-wide ${
        wrap ? "max-w-full whitespace-normal py-0.5 text-left leading-snug" : "whitespace-nowrap"
      } ${className}`}
    >
      <Icon />
      {children}
    </span>
  );
}
