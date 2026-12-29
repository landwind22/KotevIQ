import { useTranslation } from "react-i18next";
import type { RecoveryKit } from "../../bindings/schema";
import { Button } from "./button";

/** The three sheets of a new recovery kit. Printing gives each sheet a page and leaves out the rest of the window. */
export function RecoverySheets({ kit }: { kit: RecoveryKit }) {
  const { t } = useTranslation();
  return (
    <>
      <ol data-print-alone className="flex flex-col gap-3 print:block">
        {kit.shares.map((share, index) => (
          <li
            key={share}
            className="flex flex-col gap-1 border border-rule-strong bg-paper p-3 print:break-after-page print:border-0 print:last:break-after-auto"
          >
            <h3 className="font-semibold text-sm">{t("enrol.start.sheet", { n: index + 1 })}</h3>
            <p className="text-sm">{t("enrol.start.kitCode", { code: kit.code })}</p>
            <p className="wrap-anywhere font-mono text-lg tracking-wider">{share}</p>
            <p className="text-ink-2 text-sm">{t("enrol.start.sheetUse")}</p>
          </li>
        ))}
      </ol>
      <div>
        <Button onClick={() => window.print()}>{t("enrol.start.print")}</Button>
      </div>
    </>
  );
}
