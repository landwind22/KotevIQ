import { useIsMutating, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import type { OrganisationNames } from "../../bindings/schema";
import { useApi, useSession } from "../../shared/core";
import { Button } from "../../shared/ui/button";
import { Chip } from "../../shared/ui/chip";
import { Field, TextArea } from "../../shared/ui/field";
import { AlertIcon } from "../../shared/ui/icons";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";

const SAVE = ["set-organisation-names"];

type List = keyof OrganisationNames;

const TEXTS = { names: "organisationNames", clients: "clientNames" } as const satisfies Record<List, string>;

/** Both lists are one signed file, so each save sends the other one as it is. */
function NamesForm({ list, lists }: { list: List; lists: OrganisationNames }) {
  const names = lists[list];
  const texts = TEXTS[list];
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const alertId = useId();
  /** What the Authority typed. Null while the form shows the saved names. */
  const [typed, setTyped] = useState<string | null>(null);
  // The save of a form that was left and opened again counts too: a second one could overtake it.
  const saving = useIsMutating({ mutationKey: SAVE }) > 0;
  const save = useMutation({
    mutationKey: SAVE,
    // A column that was copied from a spreadsheet may hold tabs.
    mutationFn: (text: string) =>
      api.setOrganisationNames({ ...lists, [list]: text.split(/[\n\t]/).filter((name) => name.trim() !== "") }),
    onSuccess: async (saved, text) => {
      // A read that began before the save would put the old names back.
      await queryClient.cancelQueries({ queryKey: ["organisation-names"] });
      queryClient.setQueryData(["organisation-names"], saved);
      // What was typed while the names were being saved stays.
      setTyped((now) => (now === text ? null : now));
      // Whose document each file is follows from the names.
      void queryClient.invalidateQueries({ queryKey: ["final-polish"] });
      void queryClient.invalidateQueries({ queryKey: ["heritage-search"] });
      // An offered passage that names a new client is held back at once.
      void queryClient.invalidateQueries({ queryKey: ["offered-passages"] });
    },
  });
  const invalid = save.error instanceof CoreRefusal && save.error.code === "invalid";
  let failure: string | null = null;
  if (save.error) failure = t(`${texts}.${invalid ? "invalid" : "failed"}`);
  let saved: string | null = null;
  // Not while something typed since waits to be saved.
  if (save.isSuccess && typed === null) saved = t(`${texts}.${names.length > 0 ? "saved" : "removed"}`);
  return (
    <form
      className="flex flex-col items-start gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        if (!saving) save.mutate(typed ?? names.join("\n"));
      }}
    >
      <Field
        label={t(`${texts}.label`)}
        hint={t(`${texts}.hint`)}
        refusedBy={invalid ? alertId : undefined}
        className="w-full max-w-[var(--prose-measure)]"
      >
        <TextArea
          rows={4}
          spellCheck={false}
          value={typed ?? names.join("\n")}
          onChange={(event) => {
            setTyped(event.target.value);
            // A reset while the names are being saved would let a second save overtake this one.
            if (save.isError || save.isSuccess) save.reset();
          }}
        />
      </Field>
      <Button type="submit" disabled={saving}>
        {t(`${texts}.save`)}
      </Button>
      <StatusRegion tone="go" message={saved} />
      <InlineAlert id={alertId} message={failure} />
    </form>
  );
}

function Names({ names }: { names: readonly string[] }) {
  if (names.length === 0) return null;
  return (
    <ul className="max-w-[var(--prose-measure)] list-disc pl-5 text-sm">
      {names.map((name) => (
        <li key={name} className="break-words">
          {name}
        </li>
      ))}
    </ul>
  );
}

/**
 * The names that tell the organisation's own files from those of others (FR-106), and the clients that no text for
 * another one may name (FR-34).
 */
export function OrganisationNamesPanel() {
  const { t } = useTranslation();
  const api = useApi();
  const session = useSession();
  const { data, isError, refetch } = useQuery({
    queryKey: ["organisation-names"],
    queryFn: () => api.organisationNames(),
  });
  if (!data) {
    return (
      isError && (
        <Panel title={t("organisationNames.title")}>
          <InlineAlert message={t("organisationNames.unread")} />
          <Button onClick={() => void refetch()}>{t("error.retry")}</Button>
        </Panel>
      )
    );
  }
  const missing = data.names.length === 0;
  const isAuthority = session.role === "authority";
  return (
    <>
      <Panel
        title={t("organisationNames.title")}
        headerAction={
          missing && (
            <Chip wrap look={{ icon: AlertIcon, className: "text-mid bg-mid-wash border-mid" }}>
              {t("organisationNames.missing")}
            </Chip>
          )
        }
      >
        <p className="max-w-[var(--prose-measure)] text-sm">{t("organisationNames.body")}</p>
        {isAuthority && <NamesForm list="names" lists={data} />}
        {!isAuthority && missing && (
          <p className="max-w-[var(--prose-measure)] text-sm">{t("organisationNames.askAuthority")}</p>
        )}
        {!isAuthority && <Names names={data.names} />}
      </Panel>
      <Panel title={t("clientNames.title")}>
        <p className="max-w-[var(--prose-measure)] text-sm">{t("clientNames.body")}</p>
        {isAuthority && <NamesForm list="clients" lists={data} />}
        {!isAuthority && data.clients.length === 0 && <p className="text-sm">{t("clientNames.none")}</p>}
        {!isAuthority && <Names names={data.clients} />}
      </Panel>
    </>
  );
}
