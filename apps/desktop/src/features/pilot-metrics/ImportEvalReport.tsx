import { useMutation, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { useTranslation } from "react-i18next";
import { type DatasetKind, PlainDate, type TenderId } from "../../bindings/schema";
import { useApi, useNow, useSession } from "../../shared/core";
import { tenderToday } from "../../shared/i18n/format";
import { Button } from "../../shared/ui/button";
import { Disclosure } from "../../shared/ui/disclosure";
import { Field, FileInput, SelectInput, TextInput } from "../../shared/ui/field";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";

/** Adds what kotev-eval measured to the table, so the screen shows numbers of this organisation's own tenders. */
export function ImportEvalReport({ tenderId }: { tenderId: TenderId }) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const today = tenderToday(useNow(), useSession().time_zone);
  const [file, setFile] = useState<File | null>(null);
  const [datasetKind, setDatasetKind] = useState<DatasetKind>("synthetic");
  const [mode, setMode] = useState("");
  const [day, setDay] = useState<string>(today);
  const save = useMutation({
    mutationFn: async () => {
      if (file === null) throw new Error("no report");
      return api.importEvalReport({
        tenderId,
        payload: await file.text(),
        datasetKind,
        mode: mode.trim(),
        measuredOn: PlainDate.parse(day),
        // kotev-eval measures neither; a report must not look as if it did.
        medianToksHundredths: null,
        peakRssMib: null,
      });
    },
    onSuccess: (metrics) => queryClient.setQueryData(["pilot-metrics", tenderId], metrics),
  });
  return (
    <Disclosure title={t("pilot.evalTitle")}>
      <form
        className="flex flex-col gap-3"
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          save.mutate();
        }}
      >
        <Field label={t("pilot.evalFile")} hint={t("pilot.evalHint")}>
          <FileInput
            required
            accept=".json,application/json"
            onChange={(event) => setFile(event.target.files?.[0] ?? null)}
          />
        </Field>
        <div className="grid gap-3 lg:grid-cols-3">
          <Field label={t("pilot.evalKind")}>
            <SelectInput
              value={datasetKind}
              onChange={(event) => setDatasetKind(event.target.value === "pilot" ? "pilot" : "synthetic")}
            >
              <option value="synthetic">{t("pilot.evalKindSynthetic")}</option>
              <option value="pilot">{t("pilot.evalKindPilot")}</option>
            </SelectInput>
          </Field>
          <Field label={t("pilot.evalMode")} hint={t("pilot.evalModeHint")}>
            <TextInput required maxLength={64} value={mode} onChange={(event) => setMode(event.target.value)} />
          </Field>
          <Field label={t("pilot.evalDay")}>
            <TextInput type="date" required max={today} value={day} onChange={(event) => setDay(event.target.value)} />
          </Field>
        </div>
        <Button type="submit" disabled={save.isPending}>
          {t("pilot.evalSubmit")}
        </Button>
      </form>
      <StatusRegion tone="go" message={save.isSuccess ? t("pilot.evalDone") : null} />
      <InlineAlert message={save.isError ? t("pilot.evalFailed") : null} />
    </Disclosure>
  );
}
