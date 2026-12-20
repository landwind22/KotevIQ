import * as Dialog from "@radix-ui/react-dialog";
import type { ComponentProps, ReactNode } from "react";

export function DrawerPortal({
  nested = false,
  maxWidth = "max-w-2xl",
  onCloseAutoFocus,
  children,
}: {
  nested?: boolean;
  maxWidth?: "max-w-2xl" | "max-w-3xl";
  onCloseAutoFocus?: ComponentProps<typeof Dialog.Content>["onCloseAutoFocus"];
  children: ReactNode;
}) {
  const scrimZ = nested ? "z-[var(--z-nested-scrim)]" : "z-[var(--z-scrim)]";
  const drawerZ = nested ? "z-[var(--z-nested-drawer)]" : "z-[var(--z-drawer)]";
  return (
    <Dialog.Portal>
      <Dialog.Overlay className={`fixed inset-0 ${scrimZ} bg-scrim`} />
      <Dialog.Content
        onCloseAutoFocus={onCloseAutoFocus}
        className={`fixed inset-y-0 right-0 ${drawerZ} flex w-full ${maxWidth} flex-col gap-[var(--drawer-gap)] overflow-y-auto border-rule-strong border-l bg-sheet p-[var(--drawer-pad)] shadow-drawer`}
      >
        {children}
      </Dialog.Content>
    </Dialog.Portal>
  );
}
