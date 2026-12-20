import { type ComponentProps, createContext, type ReactNode, useContext, useId } from "react";

export const LABEL_TEXT_CLASS = "font-medium text-ink-2 text-xs";

const FieldIdContext = createContext<string | undefined>(undefined);

const BASE_CONTROL =
  "min-h-[var(--control-min-h)] rounded-sm border border-rule-strong px-2.5 text-ink text-sm disabled:cursor-not-allowed disabled:opacity-60 aria-invalid:border-2 aria-invalid:border-nogo";

function controlClass(surface: "sheet" | "paper" = "sheet", extra = ""): string {
  const bg = surface === "sheet" ? "bg-paper" : "bg-sheet";
  return `${BASE_CONTROL} ${bg} ${extra}`.trim();
}

export function Field({
  label,
  htmlFor,
  className = "",
  children,
}: {
  label: ReactNode;
  htmlFor?: string;
  className?: string;
  children: ReactNode;
}) {
  const generatedId = useId();
  const controlId = htmlFor ?? generatedId;
  return (
    <FieldIdContext.Provider value={controlId}>
      <div className={`flex flex-col gap-1 text-xs ${className}`.trim()}>
        <label htmlFor={controlId} className={LABEL_TEXT_CLASS}>
          {label}
        </label>
        {children}
      </div>
    </FieldIdContext.Provider>
  );
}

export function TextInput({
  surface = "sheet",
  className = "",
  id,
  ...props
}: ComponentProps<"input"> & { surface?: "sheet" | "paper" }) {
  const fieldId = useContext(FieldIdContext);
  return <input id={id ?? fieldId} {...props} className={controlClass(surface, className)} />;
}

export function SelectInput({
  surface = "sheet",
  className = "",
  id,
  ...props
}: ComponentProps<"select"> & { surface?: "sheet" | "paper" }) {
  const fieldId = useContext(FieldIdContext);
  return <select id={id ?? fieldId} {...props} className={controlClass(surface, className)} />;
}

export function TextArea({
  surface = "sheet",
  className = "",
  id,
  ...props
}: ComponentProps<"textarea"> & { surface?: "sheet" | "paper" }) {
  const fieldId = useContext(FieldIdContext);
  const bg = surface === "sheet" ? "bg-paper" : "bg-sheet";
  return (
    <textarea
      id={id ?? fieldId}
      {...props}
      className={`rounded-sm border border-rule-strong ${bg} p-2.5 text-ink text-sm disabled:cursor-not-allowed disabled:opacity-60 aria-invalid:border-2 aria-invalid:border-nogo ${className}`.trim()}
    />
  );
}

export function CheckboxField({
  label,
  checked,
  onChange,
  disabled,
}: {
  label: ReactNode;
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
}) {
  return (
    <label className="inline-flex min-h-[var(--control-min-h)] cursor-pointer items-center gap-2 text-ink text-sm">
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        onChange={(e) => onChange(e.target.checked)}
        className="h-5 w-5 accent-ink"
      />
      <span>{label}</span>
    </label>
  );
}
