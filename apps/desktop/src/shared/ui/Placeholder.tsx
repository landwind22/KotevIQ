import { useTranslation } from "react-i18next";

/** A routed screen that is not built yet: its heading and nothing invented. */
export function Placeholder({ title }: { title: string }) {
  const { t } = useTranslation();
  return (
    <section aria-labelledby="placeholder-title" className="flex flex-col gap-2">
      <h1 id="placeholder-title" className="font-semibold text-2xl">
        {title}
      </h1>
      <p className="text-ink-2">{t("placeholder.notBuilt")}</p>
    </section>
  );
}
