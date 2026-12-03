import type { ReactNode } from "react";

export interface ChipLook {
  icon: () => ReactNode;
  className: string;
}

export function Chip({ look: { icon: Icon, className }, children }: { look: ChipLook; children: ReactNode }) {
  return (
    <span
      className={`inline-flex min-h-6 items-center gap-1.5 whitespace-nowrap rounded-sm border px-2 font-semibold text-xs tracking-wide ${className}`}
    >
      <Icon />
      {children}
    </span>
  );
}
