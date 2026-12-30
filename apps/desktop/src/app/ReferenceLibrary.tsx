import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../bindings/api";
import { useApi } from "../shared/core";
import { asLanguage, formatCount } from "../shared/i18n/format";
import { LibrarySourceFacts } from "../shared/library-passages";
import { Button } from "../shared/ui/button";
import { InlineAlert, StatusRegion } from "../shared/ui/notice";

const REASONS = ["invalid", "conflict", "no_vendor_key"] as const;

function reasonOf(error: unknown): (typeof REASONS)[number] | "failed" {
  return REASONS.find((reason) => error instanceof CoreRefusal && error.code === reason) ?? "failed";
}

/** The public standards and rules that searches on this PC cover (FR-94). */
export function ReferenceLibrary() {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const queryClient = useQueryClient();
  const queryKey = ["installed-library"];
  const { data: library, isError, refetch } = useQuery({ queryKey, queryFn: () => api.installedLibrary() });
  const install = useMutation({
    mutationFn: () => api.installLibraryFile(),
    onSuccess: (installed) => {
      // Null when the person closed the file dialog.
      if (installed === null) return;
      queryClient.setQueryData(queryKey, installed);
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
  return (
    <div className="flex flex-col gap-3">
      <p className="max-w-[var(--prose-measure)] text-sm">{t("library.body")}</p>
      <p className="font-semibold text-sm">
        {library.version === 0
          ? t("library.none")
          : t("library.version", { version: formatCount(library.version, lng) })}
      </p>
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
      <Button onClick={() => install.mutate()} disabled={install.isPending}>
        {t("library.choose")}
      </Button>
      <StatusRegion tone="go" message={install.data ? t("library.installed") : null} />
      <InlineAlert message={install.isError ? t(`library.refused.${reasonOf(install.error)}`) : null} />
    </div>
  );
}
