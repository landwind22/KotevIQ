import { BlockedIcon, GoIcon } from "./icons";

/** Always-mounted live error region (WCAG 4.1.3) pairing word + shape + colour. */
export function InlineAlert({ id, message }: { id?: string; message: string | null }) {
  return (
    <div id={id} role="alert" aria-live="assertive">
      {message && (
        <p className="inline-flex max-w-[var(--prose-measure)] items-center gap-2 border-2 border-nogo bg-nogo-wash px-3 py-2 font-semibold text-nogo text-sm">
          <BlockedIcon />
          <span>{message}</span>
        </p>
      )}
    </div>
  );
}

/**
 * One panel's outcome line, kept at the foot of the window while any of the panel is on screen, for a
 * panel whose buttons sit screens away from its end.
 */
export function PanelFeedback({ notice, error }: { notice: string | null; error: string | null }) {
  return (
    <div className="sticky bottom-0 bg-sheet">
      <StatusRegion message={notice} />
      <InlineAlert message={error} />
    </div>
  );
}

/** Always-mounted live confirmation region (WCAG 4.1.3). */
export function StatusRegion({ message, tone = "neutral" }: { message: string | null; tone?: "neutral" | "go" }) {
  const look =
    tone === "go" ? "border-go bg-go-wash text-go font-semibold" : "border-rule-strong bg-paper text-ink font-medium";
  return (
    <div role="status" aria-live="polite">
      {message && (
        <p className={`inline-flex max-w-[var(--prose-measure)] items-center gap-2 border px-3 py-2 text-sm ${look}`}>
          {tone === "go" && <GoIcon />}
          <span>{message}</span>
        </p>
      )}
    </div>
  );
}
