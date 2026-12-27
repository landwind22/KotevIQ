import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ProvenSet } from "../bindings/schema";
import { useApi, useSession } from "./core";
import { asLanguage, formatInstant } from "./i18n/format";
import { Button } from "./ui/button";
import { Disclosure } from "./ui/disclosure";
import { Field, TextInput } from "./ui/field";
import { InlineAlert, StatusRegion } from "./ui/notice";
import { Panel } from "./ui/panel";

const SET = ["proven-set"];
const ARCHIVE = ["proven-set-archive"];

/** The files a key holder leaves to their successor, and the lists that others in the team left (FR-96). */
export function ProvenSetPanel() {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const [fileName, setFileName] = useState("");
  const [note, setNote] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const { data } = useQuery({ queryKey: SET, queryFn: () => api.provenSet() });
  const done = (set: ProvenSet, message: string) => {
    queryClient.setQueryData(SET, set);
    setProblem(null);
    setNotice(message);
  };
  const failed = (message: string) => {
    setNotice(null);
    setProblem(message);
  };
  const add = useMutation({
    mutationFn: (item: { fileName: string; note: string }) => api.saveProvenSetItem(item),
    onSuccess: (set, item) => {
      setFileName("");
      setNote("");
      done(set, t("proven.added", { file: item.fileName }));
    },
    onError: () => failed(t("proven.failed")),
  });
  const handOver = useMutation({
    mutationFn: () => api.handOverProvenSet(),
    onSuccess: (set) => {
      void queryClient.invalidateQueries({ queryKey: ARCHIVE });
      done(set, t("proven.handedOver"));
    },
    onError: () => failed(t("proven.handOverFailed")),
  });
  const items = data?.items ?? [];
  return (
    <Panel title={t("proven.title")}>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("proven.body")}</p>
      {items.length > 0 ? <FileList items={items} /> : <p className="text-sm">{t("proven.empty")}</p>}
      <form
        className="flex flex-wrap items-end gap-3"
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          add.mutate({ fileName: fileName.trim(), note: note.trim() });
        }}
      >
        <Field label={t("proven.fileLabel")} className="min-w-[min(100%,13rem)] flex-1">
          <TextInput
            value={fileName}
            onChange={(event) => setFileName(event.target.value)}
            required
            className="w-full"
          />
        </Field>
        <Field label={t("proven.noteLabel")} className="min-w-[min(100%,13rem)] flex-1">
          <TextInput value={note} onChange={(event) => setNote(event.target.value)} className="w-full" />
        </Field>
        <Button type="submit" disabled={add.isPending}>
          {t("proven.add")}
        </Button>
      </form>
      {items.length > 0 && (
        <Button onClick={() => handOver.mutate()} disabled={handOver.isPending}>
          {t("proven.handOver")}
        </Button>
      )}
      <StatusRegion tone="go" message={notice} />
      <InlineAlert message={problem} />
      <HandedOverLists />
    </Panel>
  );
}

function FileList({ items }: { items: ProvenSet["items"] }) {
  return (
    <dl className="flex flex-col gap-2 text-sm">
      {items.map((item) => (
        <div key={item.file_name}>
          <dt className="wrap-anywhere font-semibold">{item.file_name}</dt>
          {item.note !== "" && <dd className="text-ink-2">{item.note}</dd>}
        </div>
      ))}
    </dl>
  );
}

function HandedOverLists() {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const userZone = useSession().time_zone;
  const api = useApi();
  const { data } = useQuery({ queryKey: ARCHIVE, queryFn: () => api.provenSetArchive() });
  if (!data || data.length === 0) return null;
  return (
    <div className="border-rule border-t">
      <Disclosure title={t("proven.archiveTitle")}>
        {data.map((list) => (
          <div key={`${list.person}-${list.handed_at}`} className="flex flex-col gap-2">
            <h4 className="font-semibold text-sm">
              {t("proven.handedBy", {
                person: list.person ?? t("proven.someone"),
                when: formatInstant(list.handed_at, userZone, lng),
              })}
            </h4>
            <FileList items={list.items} />
          </div>
        ))}
      </Disclosure>
    </div>
  );
}
