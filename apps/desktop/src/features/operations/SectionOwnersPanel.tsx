import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { useTranslation } from "react-i18next";
import type { TenderId } from "../../bindings/schema";
import { useApi } from "../../shared/core";
import { chosenOwners, type OwnerChoices, OwnerFields } from "../../shared/section-owners";
import { Button } from "../../shared/ui/button";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";

/** Who works on each section of this tender. The core takes no change once the bid is submitted. */
export function SectionOwnersPanel({ tenderId }: { tenderId: TenderId }) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const [choices, setChoices] = useState<OwnerChoices>({});
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const queryKey = ["section-owners", tenderId];
  const { data } = useSuspenseQuery({ queryKey, queryFn: () => api.sectionOwners({ tenderId }) });
  const save = useMutation({
    mutationFn: () => api.setSectionOwners({ tenderId, owners: chosenOwners(data, choices) }),
    onSuccess: (next) => {
      queryClient.setQueryData(queryKey, next);
      setChoices({});
      setErrorMsg(null);
      setNotice(t("owners.saved"));
      for (const stale of [["workpacks"], ["desk", tenderId], ["my-section"], ["section-owners", null]]) {
        void queryClient.invalidateQueries({ queryKey: stale });
      }
    },
    onError: () => {
      setNotice(null);
      setErrorMsg(t("owners.failed"));
      // Some sections may have changed hands before the one that was refused.
      void queryClient.invalidateQueries({ queryKey });
    },
  });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    save.mutate();
  };
  return (
    <Panel title={t("owners.title")} subtitle={t(data.can_change ? "owners.subtitle" : "owners.settled")}>
      {data.can_change ? (
        <form onSubmit={submit} className="flex flex-col gap-3">
          <OwnerFields
            data={data}
            choices={choices}
            onChoose={(next) => {
              setNotice(null);
              setChoices(next);
            }}
          />
          <div>
            <Button type="submit" disabled={save.isPending}>
              {t("owners.save")}
            </Button>
          </div>
        </form>
      ) : (
        <dl className="grid gap-x-6 gap-y-2 text-sm sm:grid-cols-2">
          {data.owners.map((owner) => (
            <div key={owner.department}>
              <dt className="font-medium text-ink-2 text-xs">{t(`department.${owner.department}`)}</dt>
              <dd>{owner.person}</dd>
            </div>
          ))}
        </dl>
      )}
      <StatusRegion tone="go" message={notice} />
      <InlineAlert message={errorMsg} />
    </Panel>
  );
}
