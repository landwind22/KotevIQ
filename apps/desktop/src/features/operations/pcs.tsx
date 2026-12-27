import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { DirectoryView } from "../../bindings/schema";
import { useApi } from "../../shared/core";
import { CheckboxField, CodeInput, Field, LABEL_TEXT_CLASS, SelectInput } from "../../shared/ui/field";

export type ListedPc = DirectoryView["devices"][number];

/** The PCs of the organisation, as this PC's directory lists them. */
export function useListedPcs(): ListedPc[] {
  const api = useApi();
  const { data } = useQuery({ queryKey: ["directory"], queryFn: () => api.directoryView() });
  return data?.devices ?? [];
}

/** What to call a PC: who uses it, their role and the end of its ID. A PC the directory lacks keeps its ID. */
export function usePcName(pcs: readonly ListedPc[]): (deviceId: string) => string {
  const { t } = useTranslation();
  return (deviceId) => {
    const pc = pcs.find((row) => row.device_id === deviceId);
    if (!pc) return deviceId;
    return t(pc.status === "active" ? "operations.keys.pc" : "operations.keys.pcInactive", {
      person: pc.person ?? t("operations.keys.unnamed"),
      role: t(`role.${pc.role}`),
      id: pc.device_id.slice(-6),
    });
  };
}

const UNLISTED = "unlisted";

/** One PC by its person's name. After a loss the directory may lack the PC, so its ID can be typed instead. */
export function PcPicker({
  label,
  pcs,
  value,
  onChange,
}: {
  label: string;
  pcs: readonly ListedPc[];
  value: string;
  onChange: (deviceId: string) => void;
}) {
  const { t } = useTranslation();
  const [unlisted, setUnlisted] = useState(false);
  const nameOf = usePcName(pcs);
  return (
    <>
      <Field label={label}>
        <SelectInput
          required
          value={unlisted ? UNLISTED : value}
          onChange={(event) => {
            const next = event.target.value;
            setUnlisted(next === UNLISTED);
            onChange(next === UNLISTED ? "" : next);
          }}
        >
          <option value="">{t("operations.keys.choosePc")}</option>
          {pcs.map((pc) => (
            <option key={pc.device_id} value={pc.device_id}>
              {nameOf(pc.device_id)}
            </option>
          ))}
          <option value={UNLISTED}>{t("operations.keys.otherPc")}</option>
        </SelectInput>
      </Field>
      {unlisted && (
        <Field label={t("operations.keys.otherPcLabel")} hint={t("operations.keys.otherPcHint")}>
          <CodeInput required value={value} onChange={(event) => onChange(event.target.value.trim())} />
        </Field>
      )}
    </>
  );
}

/** Any number of PCs by their people's names. */
export function PcChecklist({
  legend,
  hint,
  pcs,
  chosen,
  onChange,
}: {
  legend: string;
  hint?: string;
  pcs: readonly ListedPc[];
  chosen: readonly string[];
  onChange: (deviceIds: string[]) => void;
}) {
  const nameOf = usePcName(pcs);
  return (
    <fieldset className="flex min-w-0 flex-col">
      <legend className={LABEL_TEXT_CLASS}>{legend}</legend>
      {hint && <p className="max-w-[var(--prose-measure)] text-ink-2 text-xs">{hint}</p>}
      {pcs.map((pc) => (
        <CheckboxField
          key={pc.device_id}
          label={nameOf(pc.device_id)}
          checked={chosen.includes(pc.device_id)}
          onChange={(checked) =>
            onChange(checked ? [...chosen, pc.device_id] : chosen.filter((id) => id !== pc.device_id))
          }
        />
      ))}
    </fieldset>
  );
}

export const splitIds = (typed: string): string[] =>
  typed
    .split(",")
    .map((id) => id.trim())
    .filter((id) => id !== "");
