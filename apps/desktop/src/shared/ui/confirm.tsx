import * as Dialog from "@radix-ui/react-dialog";
import { type ReactNode, type RefObject, useRef } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "./button";

interface Question {
  title: string;
  body: string;
  confirmLabel: string;
  onConfirm: () => void;
  /** Takes the focus after the act, for an act that removes the row of its own button. */
  landing?: RefObject<HTMLElement | null>;
}

/**
 * Asks once, in an alert dialog that names the consequence, with the safe answer focused first
 * (WCAG 3.3.4, APG alertdialog). It stands inside a `Dialog.Root`.
 */
function QuestionDialog({
  title,
  body,
  confirmLabel,
  onConfirm,
  landing,
  opener,
}: Question & { opener: RefObject<HTMLButtonElement | null> }) {
  const { t } = useTranslation();
  const cancel = useRef<HTMLButtonElement>(null);
  // The row or group that holds the button, kept from the moment of the answer: a confirmed act disables
  // its button or removes it, and focus on it would fall back to the top of the page.
  const home = useRef<HTMLElement | null>(null);
  return (
    <Dialog.Portal>
      <Dialog.Overlay className="fixed inset-0 z-[var(--z-nested-scrim)] bg-scrim" />
      <Dialog.Content
        role="alertdialog"
        aria-modal="true"
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          cancel.current?.focus();
        }}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          if (home.current) home.current.tabIndex = -1;
          (home.current ?? opener.current)?.focus({ preventScroll: true });
          home.current = null;
        }}
        onInteractOutside={(event) => event.preventDefault()}
        className="fixed inset-0 z-[var(--z-nested-drawer)] m-auto flex h-fit max-h-[calc(100dvh-2rem)] w-[min(32rem,calc(100%-2rem))] flex-col gap-[var(--drawer-gap)] overflow-y-auto border-2 border-rule-strong bg-sheet p-[var(--drawer-pad)]"
      >
        <Dialog.Title className="font-semibold text-lg leading-tight">{title}</Dialog.Title>
        <Dialog.Description className="wrap-anywhere text-sm">{body}</Dialog.Description>
        <div className="flex flex-wrap justify-end gap-3">
          <Dialog.Close asChild>
            <Button ref={cancel}>{t("confirm.cancel")}</Button>
          </Dialog.Close>
          <Dialog.Close asChild>
            <Button
              onClick={() => {
                home.current =
                  landing?.current ?? opener.current?.closest("li") ?? opener.current?.parentElement ?? null;
                onConfirm();
              }}
            >
              {confirmLabel}
            </Button>
          </Dialog.Close>
        </div>
      </Dialog.Content>
    </Dialog.Portal>
  );
}

/** A button for an act the app cannot take back. */
export function ConfirmButton({
  disabled = false,
  describedBy,
  children,
  ...question
}: Question & {
  disabled?: boolean;
  /** The id of the row this button acts on, for a list that repeats the same button. */
  describedBy?: string;
  children: ReactNode;
}) {
  const opener = useRef<HTMLButtonElement>(null);
  return (
    <Dialog.Root>
      <Dialog.Trigger asChild>
        <Button ref={opener} disabled={disabled} aria-describedby={describedBy}>
          {children}
        </Button>
      </Dialog.Trigger>
      <QuestionDialog {...question} opener={opener} />
    </Dialog.Root>
  );
}

/** The submit button of a form whose act the app cannot take back: the form checks its values, then opens the question. */
export function ConfirmSubmit({
  open,
  onClose,
  disabled,
  children,
  ...question
}: Question & { open: boolean; onClose: () => void; disabled: boolean; children: ReactNode }) {
  const opener = useRef<HTMLButtonElement>(null);
  return (
    <Dialog.Root open={open} onOpenChange={(next) => !next && onClose()}>
      <Button ref={opener} type="submit" disabled={disabled}>
        {children}
      </Button>
      <QuestionDialog {...question} opener={opener} />
    </Dialog.Root>
  );
}
