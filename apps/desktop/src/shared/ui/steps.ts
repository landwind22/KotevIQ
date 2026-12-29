import { useEffect, useRef } from "react";

/** Give the returned ref to what holds the steps (`tabIndex={-1}`): each change of step moves the focus to its top. */
export function useStepFocus(step: string) {
  const top = useRef<HTMLDivElement>(null);
  const shown = useRef(step);
  useEffect(() => {
    if (shown.current === step) return;
    shown.current = step;
    top.current?.focus();
  }, [step]);
  return top;
}
