import { useMutation, useQuery } from "@tanstack/react-query";
import { type FormEvent, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { useApi } from "../../shared/core";
import { useOpenTender } from "../../shared/join-tender";
import { chosenOwners, type OwnerChoices, OwnerFields } from "../../shared/section-owners";
import { Button } from "../../shared/ui/button";
import { Field, TextInput } from "../../shared/ui/field";
import { InlineAlert } from "../../shared/ui/notice";

/** Opens a tender. Its documents come next, so it leads to the screen that takes them. */
export function CreateTenderForm() {
  const { t } = useTranslation();
  const api = useApi();
  const openTender = useOpenTender();
  const errorId = useId();
  const [title, setTitle] = useState("");
  const [buyer, setBuyer] = useState("");
  const [referenceNo, setReferenceNo] = useState("");
  const [jurisdiction, setJurisdiction] = useState("");
  const [choices, setChoices] = useState<OwnerChoices>({});
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  // Without an answer the form still works: the core then keeps the owners of the last tender.
  const { data: owners } = useQuery({
    queryKey: ["section-owners", null],
    queryFn: () => api.sectionOwners({ tenderId: null }),
  });
  const create = useMutation({
    mutationFn: () =>
      api.createWorkpack({
        title: title.trim(),
        buyer: buyer.trim() || null,
        referenceNo: referenceNo.trim() || null,
        jurisdiction: jurisdiction.trim() || null,
        owners: owners ? chosenOwners(owners, choices) : [],
      }),
    onSuccess: (summary) => openTender(summary.tender_id, "operations"),
    onError: () => setErrorMsg(t("workpack.createFailed")),
  });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (title.trim() === "") {
      setErrorMsg(t("workpack.titleMissing"));
      return;
    }
    setErrorMsg(null);
    create.mutate();
  };
  return (
    <form noValidate onSubmit={submit} className="flex flex-col gap-3">
      <div className="grid gap-3 sm:grid-cols-2">
        <Field label={t("workpack.titleLabel")} refusedBy={errorMsg === null ? undefined : errorId}>
          <TextInput required maxLength={160} value={title} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        <Field label={t("workpack.buyerLabel")}>
          <TextInput maxLength={160} value={buyer} onChange={(e) => setBuyer(e.target.value)} />
        </Field>
        <Field label={t("workpack.refLabel")}>
          <TextInput maxLength={120} value={referenceNo} onChange={(e) => setReferenceNo(e.target.value)} />
        </Field>
        <Field label={t("workpack.jurisdictionLabel")}>
          <TextInput maxLength={120} value={jurisdiction} onChange={(e) => setJurisdiction(e.target.value)} />
        </Field>
      </div>
      {owners && (
        <fieldset className="flex min-w-0 flex-col gap-3 border-rule border-t pt-3">
          <legend className="float-left font-semibold text-sm">{t("owners.title")}</legend>
          <p className="max-w-[var(--prose-measure)] text-ink-2 text-xs">{t("owners.startHint")}</p>
          <OwnerFields data={owners} choices={choices} onChoose={setChoices} />
        </fieldset>
      )}
      <div>
        <Button type="submit" disabled={create.isPending}>
          {t("workpack.createButton")}
        </Button>
      </div>
      <InlineAlert id={errorId} message={errorMsg} />
    </form>
  );
}
