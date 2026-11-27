import { useTranslation } from "react-i18next";
import { Placeholder } from "../../shared/ui/Placeholder";

export function AlertsScreen() {
  const { t } = useTranslation();
  return <Placeholder title={t("nav.alerts")} />;
}
