import { type ComponentProps, createContext, type ReactNode, useContext, useId } from "react";

export const LABEL_TEXT_CLASS = "font-medium text-ink-2 text-xs";

interface FieldLink {
  id?: string;
  "aria-describedby"?: string | undefined;
  "aria-invalid"?: true | undefined;
}

const FieldContext = createContext<FieldLink>({});

// A control never outgrows its column, and touch text is 16px so that iOS does not zoom the page on focus.
const BASE_CONTROL =
  "min-h-[var(--control-min-h)] min-w-0 max-w-full pointer-coarse:text-base rounded-sm border border-rule-strong px-2.5 text-ink text-sm disabled:cursor-not-allowed disabled:opacity-60 aria-invalid:border-2 aria-invalid:border-nogo";

function controlClass(surface: "sheet" | "paper" = "sheet", extra = ""): string {
  const bg = surface === "sheet" ? "bg-paper" : "bg-sheet";
  return `${BASE_CONTROL} ${bg} ${extra}`.trim();
}

/** Ties a label, a hint and the alert that refused the value to one control (WCAG 1.3.1, 3.3.1). */
export function Field({
  label,
  htmlFor,
  hint,
  refusedBy,
  className = "",
  children,
}: {
  label: ReactNode;
  htmlFor?: string;
  hint?: ReactNode;
  /** The id of the alert that says what is wrong with this value, while it is shown. */
  refusedBy?: string | undefined;
  className?: string;
  children: ReactNode;
}) {
  const generatedId = useId();
  const hintId = useId();
  const controlId = htmlFor ?? generatedId;
  const describedBy = [hint ? hintId : undefined, refusedBy].filter(Boolean).join(" ");
  return (
    <FieldContext.Provider
      value={{
        id: controlId,
        "aria-describedby": describedBy || undefined,
        "aria-invalid": refusedBy ? true : undefined,
      }}
    >
      <div className={`flex min-w-0 flex-col gap-1 text-xs ${className}`.trim()}>
        <label htmlFor={controlId} className={LABEL_TEXT_CLASS}>
          {label}
        </label>
        {hint && (
          <p id={hintId} className="max-w-[var(--prose-measure)] text-ink-2">
            {hint}
          </p>
        )}
        {children}
      </div>
    </FieldContext.Provider>
  );
}

export function TextInput({
  surface = "sheet",
  className = "",
  ...props
}: ComponentProps<"input"> & { surface?: "sheet" | "paper" }) {
  return <input {...useContext(FieldContext)} {...props} className={controlClass(surface, className)} />;
}

/** A code, a key or a printed share: monospace, and kept out of autofill and the spell checker's reach. */
export function CodeInput({ className = "", ...props }: ComponentProps<typeof TextInput>) {
  return (
    <TextInput
      autoComplete="off"
      autoCapitalize="none"
      autoCorrect="off"
      spellCheck={false}
      {...props}
      className={`font-mono ${className}`.trim()}
    />
  );
}

export function SelectInput({
  surface = "sheet",
  className = "",
  ...props
}: ComponentProps<"select"> & { surface?: "sheet" | "paper" }) {
  return <select {...useContext(FieldContext)} {...props} className={controlClass(surface, className)} />;
}

export function TextArea({
  surface = "sheet",
  className = "",
  ...props
}: ComponentProps<"textarea"> & { surface?: "sheet" | "paper" }) {
  const bg = surface === "sheet" ? "bg-paper" : "bg-sheet";
  return (
    <textarea
      {...useContext(FieldContext)}
      {...props}
      className={`min-w-0 max-w-full pointer-coarse:text-base rounded-sm border border-rule-strong ${bg} p-2.5 text-ink text-sm disabled:cursor-not-allowed disabled:opacity-60 aria-invalid:border-2 aria-invalid:border-nogo ${className}`.trim()}
    />
  );
}

/** The browser's own file control, with its button drawn as the app draws a button. */
export function FileInput(props: Omit<ComponentProps<"input">, "type" | "className">) {
  return (
    <input
      {...useContext(FieldContext)}
      {...props}
      type="file"
      className="max-w-full self-start rounded-sm text-ink text-sm file:mr-3 file:min-h-[var(--control-min-h)] file:rounded-sm file:border file:border-rule-strong file:border-solid file:bg-paper file:px-3 file:text-ink hover:file:bg-sheet disabled:cursor-not-allowed disabled:opacity-60 aria-invalid:ring-2 aria-invalid:ring-nogo"
    />
  );
}

export function CheckboxField({
  label,
  checked,
  onChange,
  disabled,
  describedBy,
}: {
  label: ReactNode;
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  /** The ID of the text that explains the box, or why it is closed. */
  describedBy?: string;
}) {
  return (
    <label className="inline-flex min-h-[var(--control-min-h)] cursor-pointer items-center gap-2 text-ink text-sm">
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        aria-describedby={describedBy}
        onChange={(e) => onChange(e.target.checked)}
        className="h-5 w-5 shrink-0 accent-ink"
      />
      <span>{label}</span>
    </label>
  );
}
