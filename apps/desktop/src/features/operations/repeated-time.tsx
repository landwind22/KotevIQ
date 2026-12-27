import { useTranslation } from "react-i18next";
import { AlertIcon } from "../../shared/ui/icons";

/** Says that the clocks go back over a typed time, and which of the two moments is meant. */
export function RepeatedTime() {
  const { t } = useTranslation();
  return (
    <p className="inline-flex items-center gap-1.5 font-semibold text-mid">
      <AlertIcon />
      {t("operations.deadline.repeatedTime")}
    </p>
  );
}
