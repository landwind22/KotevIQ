import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../bindings/api";
import { copyText } from "../shared/clipboard";
import { useApi } from "../shared/core";
import { Button } from "../shared/ui/button";
import { AlertIcon } from "../shared/ui/icons";
import { InlineAlert, StatusRegion } from "../shared/ui/notice";

const ONCE_A_DAY = 24 * 3_600_000;

/** Asks for a new version when the window opens and once a day after, so a security fix does not wait to be looked for. */
function useUpdate() {
  const api = useApi();
  return useQuery({
    queryKey: ["update"],
    queryFn: () => api.checkForUpdate(),
    staleTime: ONCE_A_DAY,
    refetchInterval: ONCE_A_DAY,
  });
}

function InstallUpdate({ version }: { version: string }) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const install = useMutation({
    mutationFn: () => api.installUpdate({ version }),
    onSuccess: (update) => queryClient.setQueryData(["update"], update),
  });
  const notGenuine = install.error instanceof CoreRefusal && install.error.code === "update_not_genuine";
  return (
    <>
      <Button onClick={() => install.mutate()} disabled={install.isPending}>
        {t(install.isPending ? "update.installing" : "update.install", { version })}
      </Button>
      <InlineAlert message={install.isError ? t(notGenuine ? "update.notGenuine" : "update.installFailed") : null} />
    </>
  );
}

/** A line across the top while a new version waits. It asks nothing until the person wants it. */
export function UpdateNotice() {
  const { t } = useTranslation();
  const { data: update } = useUpdate();
  if (update?.state !== "available" || update.version === null) return null;
  return (
    <section
      aria-label={t("update.title")}
      className="flex flex-wrap items-center gap-x-4 gap-y-2 border-mid border-b bg-mid-wash px-4 py-2 text-sm md:px-6 print:hidden"
    >
      <p className="inline-flex items-center gap-1.5 font-medium">
        <AlertIcon />
        <span>{t("update.available", { version: update.version })}</span>
      </p>
      <InstallUpdate version={update.version} />
    </section>
  );
}

/** The version that runs, and a check for a newer one on demand. */
export function Updates() {
  const { t } = useTranslation();
  const { data: update, isFetching, isError, refetch } = useUpdate();
  return (
    <div className="flex flex-col gap-3">
      {update && (
        <p className="max-w-[var(--prose-measure)] text-sm">
          {t(`update.state.${update.state}`, { current: update.current_version, version: update.version ?? "" })}
        </p>
      )}
      {update?.state !== "no_server" && (
        <Button onClick={() => void refetch()} disabled={isFetching}>
          {t(isFetching ? "update.checking" : "update.check")}
        </Button>
      )}
      <InlineAlert message={isError && !isFetching ? t("update.checkFailed") : null} />
    </div>
  );
}

/** What KotevIQ did and what failed, for whoever helps the person at this PC. */
export function DiagnosticLog() {
  const { t } = useTranslation();
  const api = useApi();
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const { data: log } = useQuery({ queryKey: ["diagnostic-log"], queryFn: () => api.diagnosticLog(), staleTime: 0 });
  if (!log) return null;
  const text = [`KotevIQ ${log.app_version} (${log.os})`, ...log.lines].join("\n");
  const copy = () =>
    copyText(text).then(
      () => {
        setErrorMsg(null);
        setNotice(t("diagnostics.copied"));
      },
      () => {
        setNotice(null);
        setErrorMsg(t("diagnostics.copyFailed"));
      },
    );
  return (
    <div className="flex flex-col gap-3">
      <p className="max-w-[var(--prose-measure)] text-sm">{t("diagnostics.body")}</p>
      <textarea
        readOnly
        lang="en"
        rows={8}
        value={text}
        aria-label={t("diagnostics.title")}
        className="w-full rounded-sm border border-rule-strong bg-paper p-2 font-mono text-xs"
      />
      <Button onClick={() => void copy()}>{t("diagnostics.copy")}</Button>
      <StatusRegion message={notice} />
      <InlineAlert message={errorMsg} />
    </div>
  );
}
