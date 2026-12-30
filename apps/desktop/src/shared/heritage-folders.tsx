import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { HeritageScope, IndexSummary } from "../bindings/schema";
import { useApi } from "./core";
import { asLanguage, formatCount } from "./i18n/format";
import { Button } from "./ui/button";
import { Chip } from "./ui/chip";
import { ConfirmButton } from "./ui/confirm";
import { Field, SelectInput } from "./ui/field";
import { AlertIcon, GoIcon, NoGoIcon } from "./ui/icons";
import { InlineAlert, StatusRegion } from "./ui/notice";
import { Panel } from "./ui/panel";

const FOLDERS = ["heritage-folders"];

/** The folders that this PC searches or leaves out. */
export function useHeritageFolders() {
  const api = useApi();
  return useQuery({ queryKey: FOLDERS, queryFn: () => api.heritageFolders() });
}

/**
 * The folders of past bids that this PC searches. Every key holder chooses their own: a lead on My section, the others on
 * Operations (FR-10, UC-03).
 */
export function HeritageFoldersPanel() {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const queryClient = useQueryClient();
  const rowId = useId();
  const list = useRef<HTMLUListElement>(null);
  const [allow, setAllow] = useState(true);
  const [lastIndex, setLastIndex] = useState<IndexSummary | null>(null);
  const [folderNotice, setFolderNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const { data, isError } = useHeritageFolders();
  const onUpdated = () => {
    for (const queryKey of [FOLDERS, ["heritage-search"], ["operations"], ["my-in-app-alerts"]]) {
      void queryClient.invalidateQueries({ queryKey });
    }
  };
  const fail = () => {
    setLastIndex(null);
    setFolderNotice(null);
    setErrorMsg(t("operations.heritage.failed"));
  };

  const saveFolder = useMutation({
    mutationFn: () => api.saveHeritageFolder({ allow }),
    onSuccess: (scopes) => {
      if (scopes === null) return;
      setErrorMsg(null);
      setLastIndex(null);
      onUpdated();
      setFolderNotice(t("operations.heritage.savedNotice"));
    },
    onError: fail,
  });

  const removeFolder = useMutation({
    mutationFn: (scope: HeritageScope) => api.removeHeritageFolder({ scopeId: scope.scope_id }),
    onSuccess: (scopes, scope) => {
      setErrorMsg(null);
      // The person said no in the dialog of the desktop app, so the folder is still left out.
      if (scopes.some((kept) => kept.scope_id === scope.scope_id)) return;
      setLastIndex(null);
      onUpdated();
      setFolderNotice(t("operations.heritage.removedNotice", { folder: scope.display_name }));
    },
    onError: fail,
  });

  const runIndex = useMutation({
    mutationFn: () => api.runHeritageIndex(),
    onSuccess: (summary) => {
      setErrorMsg(null);
      setLastIndex(summary);
      onUpdated();
    },
    onError: fail,
  });

  return (
    <Panel
      title={t("operations.heritage.title")}
      headerAction={
        <Button type="button" onClick={() => runIndex.mutate()} disabled={runIndex.isPending}>
          {t("operations.heritage.runButton")}
        </Button>
      }
    >
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("operations.heritage.body")}</p>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          saveFolder.mutate();
        }}
        className="flex flex-wrap items-end gap-3"
      >
        <Field label={t("operations.heritage.ruleLabel")}>
          <SelectInput value={allow ? "allow" : "exclude"} onChange={(e) => setAllow(e.target.value === "allow")}>
            <option value="allow">{t("operations.heritage.ruleAllow")}</option>
            <option value="exclude">{t("operations.heritage.ruleExclude")}</option>
          </SelectInput>
        </Field>
        <Button type="submit" disabled={saveFolder.isPending}>
          {t("operations.heritage.addButton")}
        </Button>
      </form>
      <StatusRegion
        tone={lastIndex && lastIndex.files_failed > 0 ? "neutral" : "go"}
        message={
          lastIndex
            ? lastIndex.files_failed > 0
              ? t("operations.heritage.indexedWithFailures", {
                  indexed: formatCount(lastIndex.files_indexed, lng),
                  chunks: formatCount(lastIndex.chunks_written, lng),
                  failed: formatCount(lastIndex.files_failed, lng),
                })
              : t("operations.heritage.indexedNotice", {
                  indexed: formatCount(lastIndex.files_indexed, lng),
                  chunks: formatCount(lastIndex.chunks_written, lng),
                })
            : folderNotice
        }
      />
      <InlineAlert message={errorMsg ?? (isError ? t("operations.heritage.unread") : null)} />
      <ul ref={list} aria-label={t("operations.heritage.title")} className="text-sm">
        {data?.scopes.map((scope) => (
          <li
            key={scope.scope_id}
            className="flex flex-wrap items-center justify-between gap-2 border-rule border-b py-2.5 last:border-b-0"
          >
            <span id={`${rowId}-${scope.scope_id}`} className="mr-auto font-mono text-xs">
              {scope.display_name}
            </span>
            <Chip
              look={
                scope.rule === "allow"
                  ? { icon: GoIcon, className: "text-go bg-go-wash border-go" }
                  : { icon: NoGoIcon, className: "text-ink-2 bg-paper border-rule-strong" }
              }
            >
              {scope.rule === "allow" ? t("operations.heritage.searched") : t("operations.heritage.leftOut")}
            </Chip>
            <ConfirmButton
              describedBy={`${rowId}-${scope.scope_id}`}
              disabled={removeFolder.isPending}
              title={t("operations.heritage.removeTitle", { folder: scope.display_name })}
              body={t(
                scope.rule === "allow" ? "operations.heritage.removeSearched" : "operations.heritage.removeLeftOut",
              )}
              confirmLabel={t("operations.heritage.removeButton")}
              landing={list}
              onConfirm={() => removeFolder.mutate(scope)}
            >
              {t("operations.heritage.removeButton")}
            </ConfirmButton>
          </li>
        ))}
      </ul>
      {data && data.locked_files.length > 0 && (
        <p className="inline-flex items-center gap-1.5 font-medium text-mid text-xs">
          <AlertIcon />
          <span>{t("operations.heritage.lockedFiles", { count: formatCount(data.locked_files.length, lng) })}</span>
        </p>
      )}
    </Panel>
  );
}
