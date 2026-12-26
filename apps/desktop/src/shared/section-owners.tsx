import { useTranslation } from "react-i18next";
import type { SectionOwner } from "../bindings/api";
import type { Department, KeyId, SectionOwners } from "../bindings/schema";
import { Field, SelectInput } from "./ui/field";

/** What the person picked in place of the owners the core answered with. */
export type OwnerChoices = Partial<Record<Department, KeyId>>;

export const chosenOwners = (data: SectionOwners, choices: OwnerChoices): SectionOwner[] =>
  data.owners.map((row) => ({ department: row.department, keyId: choices[row.department] ?? row.key_id }));

/** One list of people for each section of a tender. */
export function OwnerFields({
  data,
  choices,
  onChoose,
}: {
  data: Pick<SectionOwners, "owners" | "people">;
  choices: OwnerChoices;
  onChoose: (choices: OwnerChoices) => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="grid gap-3 sm:grid-cols-2">
      {data.owners.map((row) => {
        const chosen = choices[row.department] ?? row.key_id;
        const gone = !row.active && chosen === row.key_id;
        return (
          <Field
            key={row.department}
            label={t(`department.${row.department}`)}
            hint={gone ? t("owners.gone", { person: row.person }) : undefined}
          >
            <SelectInput
              value={chosen}
              onChange={(e) => onChoose({ ...choices, [row.department]: e.target.value as KeyId })}
            >
              {!row.active && <option value={row.key_id}>{t("owners.goneOption", { person: row.person })}</option>}
              {data.people.map((person) => (
                <option key={person.key_id} value={person.key_id}>
                  {person.person}
                </option>
              ))}
            </SelectInput>
          </Field>
        );
      })}
    </div>
  );
}
