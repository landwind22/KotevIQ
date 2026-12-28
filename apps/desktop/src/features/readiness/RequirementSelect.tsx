import { useTranslation } from "react-i18next";
import type { ReqId, Requirement } from "../../bindings/schema";
import { asLanguage, formatCount } from "../../shared/i18n/format";
import { Field, SelectInput } from "../../shared/ui/field";

/** Enough of the text to tell two requirements of one clause apart. */
const inShort = (quote: string) => (quote.length > 70 ? `${quote.slice(0, 70).trimEnd()}…` : quote);

/** One requirement of a list, with its whole text once it is chosen. */
export function RequirementSelect({
  requirements,
  chosen,
  onChoose,
  hint,
}: {
  requirements: Requirement[];
  chosen: Requirement | undefined;
  onChoose: (reqId: ReqId) => void;
  /** Which requirements the list holds, when it does not follow the filters. */
  hint?: string;
}) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  return (
    <>
      <Field label={t("readiness.choose.requirement")} hint={hint ?? t("readiness.choose.requirementHint")}>
        <SelectInput required value={chosen?.req_id ?? ""} onChange={(event) => onChoose(event.target.value as ReqId)}>
          <option value="">{t("readiness.choose.chooseRequirement")}</option>
          {requirements.map((r) => (
            <option key={r.req_id} value={r.req_id}>
              {t("explain.clause", { clause: r.clause_ref ?? "?", page: formatCount(r.page, lng) })}: {inShort(r.quote)}
            </option>
          ))}
        </SelectInput>
      </Field>
      {chosen && <p className="max-w-[var(--prose-measure)] text-sm">{chosen.quote}</p>}
    </>
  );
}
