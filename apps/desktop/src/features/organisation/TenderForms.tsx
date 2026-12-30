import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { type FormEvent, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { isClockOff } from "../../bindings/api";
import { TenderId } from "../../bindings/schema";
import { useApi } from "../../shared/core";
import { chosenOwners, type OwnerChoices, OwnerFields } from "../../shared/section-owners";
import { Button } from "../../shared/ui/button";
import { CodeInput, Field, TextInput } from "../../shared/ui/field";
import { InlineAlert } from "../../shared/ui/notice";

/** Reads the tender list again, then opens `tenderId` on the given screen. */
function useOpenTender() {
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  return async (tenderId: TenderId, screen: string) => {
    await Promise.all(
      [["session"], ["workpacks"]].map((queryKey) => queryClient.invalidateQueries({ queryKey, refetchType: "all" })),
    );
    await navigate({ to: `/tenders/$tenderId/${screen}`, params: { tenderId } });
  };
}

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

/** Joins a tender by the ID a colleague copied. Only a hosted Work Pack needs it. */
export function JoinTenderForm({ home }: { home: string }) {
  const { t } = useTranslation();
  const api = useApi();
  const openTender = useOpenTender();
  const errorId = useId();
  const [joinId, setJoinId] = useState("");
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const join = useMutation({
    mutationFn: (tenderId: TenderId) => api.joinWorkpack({ tenderId }),
    onSuccess: (summary) => openTender(summary.tender_id, home),
    onError: (error) => setErrorMsg(t(isClockOff(error) ? "workpack.joinClockOff" : "workpack.joinFailed")),
  });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const typed = TenderId.safeParse(joinId.trim().toLowerCase());
    if (!typed.success) {
      setErrorMsg(t("workpack.joinMistyped"));
      return;
    }
    setErrorMsg(null);
    join.mutate(typed.data);
  };
  return (
    <form noValidate onSubmit={submit} className="flex flex-col gap-3">
      <Field
        label={t("workpack.joinIdLabel")}
        hint={t("workpack.joinIdHint")}
        refusedBy={errorMsg === null ? undefined : errorId}
      >
        <CodeInput value={joinId} onChange={(e) => setJoinId(e.target.value)} maxLength={70} className="w-full" />
      </Field>
      <div>
        <Button type="submit" disabled={join.isPending}>
          {t("workpack.joinButton")}
        </Button>
      </div>
      <InlineAlert id={errorId} message={errorMsg} />
    </form>
  );
}
