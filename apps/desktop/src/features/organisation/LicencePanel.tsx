import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { Licence } from "../../bindings/schema";
import { copyText } from "../../shared/clipboard";
import { useApi } from "../../shared/core";
import { asLanguage, formatCount, formatLastDay } from "../../shared/i18n/format";
import { LicenceFileButton } from "../../shared/licence-file";
import { Button } from "../../shared/ui/button";
import { Chip, type ChipLook } from "../../shared/ui/chip";
import { AlertIcon, BlockedIcon, GoIcon } from "../../shared/ui/icons";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";

const GOOD: ChipLook = { icon: GoIcon, className: "text-go bg-go-wash border-go" };
const LOOK_AT_IT: ChipLook = { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid" };
const REFUSED: ChipLook = { icon: BlockedIcon, className: "text-nogo bg-nogo-wash border-nogo" };
const LOOK: Record<Licence["state"], ChipLook> = {
  current: GOOD,
  expires_soon: LOOK_AT_IT,
  not_installed: LOOK_AT_IT,
  no_vendor_key: LOOK_AT_IT,
  expired: REFUSED,
  refused: REFUSED,
};
/** The most people each package allows, as `Package::key_limit` in the core. */
const PEOPLE = { core: 5, extended: 7 };

function ActivationCode({ code }: { code: string }) {
  const { t } = useTranslation();
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const copy = () =>
    copyText(code).then(
      () => {
        setErrorMsg(null);
        setNotice(t("licence.codeCopied"));
      },
      () => {
        setNotice(null);
        setErrorMsg(t("licence.codeCopyFailed"));
      },
    );
  return (
    <div className="flex flex-col gap-2">
      <h3 className="font-semibold text-sm">{t("licence.codeTitle")}</h3>
      <p className="max-w-[var(--prose-measure)] text-sm">{t("licence.codeHint")}</p>
      <p className="break-all font-mono text-sm">{code}</p>
      <Button onClick={() => void copy()}>{t("licence.copyCode")}</Button>
      <StatusRegion message={notice} />
      <InlineAlert message={errorMsg} />
    </div>
  );
}

/** The licence of this PC: whether it holds, until when, and what the vendor needs to issue one. */
export function LicencePanel() {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const { data: licence } = useQuery({ queryKey: ["licence"], queryFn: () => api.licence() });
  if (!licence) return null;
  return (
    <Panel
      title={t("licence.title")}
      headerAction={
        <Chip wrap look={LOOK[licence.state]}>
          {t(`licence.state.${licence.state}`)}
        </Chip>
      }
    >
      <p className="max-w-[var(--prose-measure)] text-sm">
        {licence.package !== null && licence.expires_at !== null
          ? t(`licence.body.${licence.state}`, {
              people: formatCount(PEOPLE[licence.package], lng),
              day: formatLastDay(licence.expires_at, lng),
            })
          : t(`licence.body.${licence.state}`)}
      </p>
      {licence.state !== "no_vendor_key" && (
        <>
          <LicenceFileButton />
          {licence.activation_code !== null && <ActivationCode code={licence.activation_code} />}
        </>
      )}
    </Panel>
  );
}
