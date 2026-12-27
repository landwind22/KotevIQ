import { useIsMutating, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import { useApi, useSession } from "../../shared/core";
import { Button } from "../../shared/ui/button";
import { Chip } from "../../shared/ui/chip";
import { Field, TextArea } from "../../shared/ui/field";
import { AlertIcon } from "../../shared/ui/icons";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";

const SAVE = ["set-organisation-names"];

function NamesForm({ names }: { names: readonly string[] }) {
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
      api.setOrganisationNames({ names: text.split(/[\n\t]/).filter((name) => name.trim() !== "") }),
    onSuccess: async (saved, text) => {
      // A read that began before the save would put the old names back.
      await queryClient.cancelQueries({ queryKey: ["organisation-names"] });
      queryClient.setQueryData(["organisation-names"], saved);
      // What was typed while the names were being saved stays.
      setTyped((now) => (now === text ? null : now));
      // Whose document each file is follows from the names.
      void queryClient.invalidateQueries({ queryKey: ["final-polish"] });
      void queryClient.invalidateQueries({ queryKey: ["heritage-search"] });
    },
  });
  const invalid = save.error instanceof CoreRefusal && save.error.code === "invalid";
  let failure: string | null = null;
  if (save.error) failure = t(invalid ? "organisationNames.invalid" : "organisationNames.failed");
  let saved: string | null = null;
  // Not while something typed since waits to be saved.
  if (save.isSuccess && typed === null)
    saved = t(names.length > 0 ? "organisationNames.saved" : "organisationNames.removed");
  return (
    <form
      className="flex flex-col items-start gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        if (!saving) save.mutate(typed ?? names.join("\n"));
      }}
    >
      <Field
        label={t("organisationNames.label")}
        hint={t("organisationNames.hint")}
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
        {t("organisationNames.save")}
      </Button>
      <StatusRegion tone="go" message={saved} />
      <InlineAlert id={alertId} message={failure} />
    </form>
  );
}

/** The names that tell the organisation's own files from those of others (FR-106). */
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
  return (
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
      {session.role === "authority" && <NamesForm names={data.names} />}
      {session.role !== "authority" && missing && (
        <p className="max-w-[var(--prose-measure)] text-sm">{t("organisationNames.askAuthority")}</p>
      )}
      {session.role !== "authority" && !missing && (
        <ul className="max-w-[var(--prose-measure)] list-disc pl-5 text-sm">
          {data.names.map((name) => (
            <li key={name} className="break-words">
              {name}
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}
