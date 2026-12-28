import { useCallback, useRef, useState } from "react";
import { asOneLine } from "../../shared/one-line";

/** The reason typed for each suggestion, so that a look at another one loses nothing. */
export function useReasons() {
  const [typed, setTyped] = useState<Record<string, string>>({});
  const [missingFor, setMissingFor] = useState<string | null>(null);
  const reasonRef = useRef<HTMLTextAreaElement | null>(null);

  /** The reason to send, or null once the field has asked for one that is needed and missing. */
  const reasonFor = useCallback(
    (suggestionId: string, needed: boolean): string | null => {
      const reason = asOneLine(typed[suggestionId] ?? "");
      const missing = needed && reason === "";
      setMissingFor(missing ? suggestionId : null);
      if (missing) reasonRef.current?.focus();
      return missing ? null : reason;
    },
    [typed],
  );

  const fieldFor = (suggestionId: string) => ({
    reason: typed[suggestionId] ?? "",
    reasonRef,
    reasonMissing: missingFor === suggestionId,
    onReason: (reason: string) => {
      setTyped((earlier) => ({ ...earlier, [suggestionId]: reason }));
      setMissingFor(null);
    },
  });
  /** The reason went with its decision. A second decision, after this one is taken back, needs its own. */
  const forget = (suggestionId: string) => setTyped(({ [suggestionId]: _sent, ...others }) => others);
  return { reasonFor, fieldFor, forget };
}
