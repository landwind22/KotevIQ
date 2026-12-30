import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { type FormEvent, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { isClockOff } from "../bindings/api";
import { TenderId } from "../bindings/schema";
import { useApi } from "./core";
import { Button } from "./ui/button";
import { CodeInput, Field } from "./ui/field";
import { InlineAlert } from "./ui/notice";
import { Panel } from "./ui/panel";

/** Reads the tender list again, then opens `tenderId` on the given screen. */
export function useOpenTender() {
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  return async (tenderId: TenderId, screen: string) => {
    await Promise.all(
      [["session"], ["workpacks"]].map((queryKey) => queryClient.invalidateQueries({ queryKey, refetchType: "all" })),
    );
    await navigate({ to: `/tenders/$tenderId/${screen}`, params: { tenderId } });
  };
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

/**
 * The next tender of a Department Lead, who has no Organisation screen. A shared folder shows a new tender by itself. The
 * hosted service lists none, so there a lead joins each one by its ID.
 */
export function JoinNextTenderPanel() {
  const { t } = useTranslation();
  const api = useApi();
  const { data: place } = useQuery({ queryKey: ["work-pack-place"], queryFn: () => api.workPackPlace() });
  if (place?.kind !== "hosted_api") return null;
  return (
    <Panel title={t("workpack.joinTitle")}>
      <JoinTenderForm home="my-section" />
    </Panel>
  );
}
