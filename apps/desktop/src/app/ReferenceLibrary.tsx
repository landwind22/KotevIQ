import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../bindings/api";
import type { LibraryNotice } from "../bindings/schema";
import { useApi } from "../shared/core";
import { asLanguage, formatCount, formatPlainDate } from "../shared/i18n/format";
import { LibrarySourceFacts } from "../shared/library-passages";
import { Button } from "../shared/ui/button";
import { AlertIcon } from "../shared/ui/icons";
import { InlineAlert, StatusRegion } from "../shared/ui/notice";

const REASONS = ["invalid", "conflict", "no_vendor_key"] as const;
const ONCE_A_DAY = 24 * 3_600_000;

function reasonOf(error: unknown): (typeof REASONS)[number] | "failed" {
  return REASONS.find((reason) => error instanceof CoreRefusal && error.code === reason) ?? "failed";
}

function noticeMessage(
  t: TFunction,
  lng: ReturnType<typeof asLanguage>,
  installedVersion: number,
  notice: LibraryNotice,
): string {
  const values = {
    version: formatCount(notice.version, lng),
    count: notice.source_count,
    date: formatPlainDate(notice.published_on, lng),
  };
  return installedVersion === 0
    ? t("library.updateAvailableNone", values)
    : t("library.updateAvailable", values);
}

export function LibraryUpdateNotice() {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const queryClient = useQueryClient();
  const { data } = useQuery({
    queryKey: ["library-update"],
    queryFn: async () => {
      const updated = await api.checkLibraryUpdate().catch(() => api.installedLibrary());
      if (queryClient.getQueryState(["installed-library"])?.status === "success") {
        queryClient.setQueryData(["installed-library"], updated);
      }
      return updated;
    },
    staleTime: ONCE_A_DAY,
    refetchInterval: ONCE_A_DAY,
  });
  const notice = data?.newer_available;
  if (!data || !notice) return null;
  return (
    <section
      aria-label={t("library.updateTitle")}
      className="flex flex-wrap items-center gap-x-4 gap-y-2 border-mid border-b bg-mid-wash px-4 py-2 text-sm md:px-6 print:hidden"
    >
      <p className="inline-flex items-center gap-1.5 font-medium">
        <AlertIcon />
        <span>{noticeMessage(t, lng, data.version, notice)}</span>
      </p>
      <span className="text-ink-2 text-xs">{t("library.updateHint")}</span>
    </section>
  );
}

/** The public standards and rules that searches on this PC cover (FR-94). */
export function ReferenceLibrary() {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const queryClient = useQueryClient();
  const queryKey = ["installed-library"];
  const { data: library, isError, refetch } = useQuery({ queryKey, queryFn: () => api.installedLibrary() });
  const check = useMutation({
    mutationFn: () => api.checkLibraryUpdate(),
    onSuccess: (updated) => {
      queryClient.setQueryData(queryKey, updated);
      queryClient.setQueryData(["library-update"], updated);
    },
  });
  const install = useMutation({
    mutationFn: () => api.installLibraryFile(),
    onSuccess: (installed) => {
      // Null when the person closed the file dialog.
      if (installed === null) return;
      check.reset();
      queryClient.setQueryData(queryKey, installed);
      queryClient.setQueryData(["library-update"], installed);
      void queryClient.invalidateQueries({ queryKey: ["heritage-search"] });
    },
  });
  if (!library) {
    return (
      isError && (
        <div className="flex flex-col gap-3">
          <InlineAlert message={t("library.unread")} />
          <Button onClick={() => void refetch()}>{t("error.retry")}</Button>
        </div>
      )
    );
  }
  const newer = library.newer_available;
  return (
    <div className="flex flex-col gap-3">
      <p className="max-w-[var(--prose-measure)] text-sm">{t("library.body")}</p>
      <p className="font-semibold text-sm">
        {library.version === 0
          ? t("library.none")
          : t("library.version", { version: formatCount(library.version, lng) })}
      </p>
      {newer && (
        <div className="rounded-sm border border-mid bg-mid-wash p-3 text-sm">
          <p className="font-medium">{noticeMessage(t, lng, library.version, newer)}</p>
          <p className="mt-1 font-mono text-ink-2 text-xs">
            {t("library.updateDigest", { sha: newer.library_sha256.slice(0, 12) })}
          </p>
        </div>
      )}
      {library.sources.length > 0 && (
        <ul aria-label={t("library.sources")} className="flex flex-col gap-2">
          {library.sources.map((source) => (
            <li key={source.name} className="flex flex-col gap-0.5 border-rule border-b pb-2 text-sm last:border-b-0">
              <p className="wrap-anywhere">{source.name}</p>
              <LibrarySourceFacts source={source} />
            </li>
          ))}
        </ul>
      )}
      <div className="flex flex-wrap gap-2">
        <Button onClick={() => install.mutate()} disabled={install.isPending}>
          {t("library.choose")}
        </Button>
        <Button onClick={() => check.mutate()} disabled={check.isPending}>
          {t(check.isPending ? "library.checking" : "library.check")}
        </Button>
      </div>
      <StatusRegion tone="go" message={install.data ? t("library.installed") : null} />
      <StatusRegion
        tone="neutral"
        message={check.isSuccess && !check.data.newer_available ? t("library.upToDate") : null}
      />
      <InlineAlert
        message={
          install.isError
            ? t(`library.refused.${reasonOf(install.error)}`)
            : check.isError
              ? t("library.checkFailed")
              : null
        }
      />
    </div>
  );
}
