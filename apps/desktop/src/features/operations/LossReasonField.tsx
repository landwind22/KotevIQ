import { useTranslation } from "react-i18next";
import { LossReason } from "../../bindings/schema";
import { Field, SelectInput } from "../../shared/ui/field";

export type ChosenReason = LossReason | "";

/** A list and not free text, so that the reasons of all tenders can be counted (FR-109). */
export function LossReasonField({
  label,
  value,
  onChange,
}: {
  label: string;
  value: ChosenReason;
  onChange: (reason: ChosenReason) => void;
}) {
  const { t } = useTranslation();
  return (
    <Field label={label}>
      <SelectInput value={value} onChange={(event) => onChange(event.target.value as ChosenReason)}>
        <option value="">{t("learning.reason.unknown")}</option>
        {LossReason.options.map((reason) => (
          <option key={reason} value={reason}>
            {t(`learning.reason.${reason}`)}
          </option>
        ))}
      </SelectInput>
    </Field>
  );
}
