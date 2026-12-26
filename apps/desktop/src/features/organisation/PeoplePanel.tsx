import { useMutation, useQueryClient, useSuspenseQueries } from "@tanstack/react-query";
import { type FormEvent, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../../bindings/api";
import { CodeSymbols, type DirectoryView, type KeyRing } from "../../bindings/schema";
import { useApi } from "../../shared/core";
import { download } from "../../shared/download";
import { Button } from "../../shared/ui/button";
import { ConfirmButton } from "../../shared/ui/confirm";
import { CodeInput, Field, SelectInput, TextArea, TextInput } from "../../shared/ui/field";
import { InlineAlert, PanelFeedback } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";

type Holder = KeyRing["holders"][number];
type ListedPc = DirectoryView["devices"][number];

interface Outcome {
  done: (message: string) => void;
  failed: () => void;
}

/** What to call a holder: the name the Authority gave, or the role and the end of the key until there is one. */
function useNameOf() {
  const { t } = useTranslation();
  return (holder: Holder) =>
    holder.person ?? t("people.unnamed", { role: t(`role.${holder.role}`), id: holder.key_id.slice(-6) });
}

function Person({ holder, pcs, outcome }: { holder: Holder; pcs: ListedPc[]; outcome: Outcome }) {
  const { t } = useTranslation();
  const api = useApi();
  const rowId = useId();
  const [name, setName] = useState("");
  const [successor, setSuccessor] = useState("");
  const person = useNameOf()(holder);
  const rename = useMutation({
    mutationFn: () => api.renameKey({ keyId: holder.key_id, person: name.trim() }),
    onSuccess: () => {
      outcome.done(t("people.renamed", { from: person, to: name.trim() }));
      setName("");
    },
    onError: outcome.failed,
  });
  const reassign = useMutation({
    mutationFn: () => api.reassignKey({ keyId: holder.key_id, successor: successor.trim() }),
    onSuccess: () => {
      outcome.done(t("people.reassigned", { from: person, to: successor.trim() }));
      setSuccessor("");
    },
    onError: outcome.failed,
  });
  const revoke = useMutation({
    mutationFn: () => api.revokeKey({ keyId: holder.key_id }),
    onSuccess: () => outcome.done(t("people.revoked", { person })),
    onError: outcome.failed,
  });
  const deactivate = useMutation({
    mutationFn: (pc: ListedPc) => api.markDirectoryInactive({ deviceId: pc.device_id }),
    onSuccess: () => outcome.done(t("people.pcInactive", { person })),
    onError: outcome.failed,
  });
  const team = holder.role !== "authority";
  return (
    <li className="flex flex-col gap-2 border-rule border-b py-3 last:border-b-0">
      <div id={rowId} className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
        <h3 className="wrap-anywhere font-semibold text-sm">{person}</h3>
        <p className="text-ink-2 text-sm">
          {t("people.roleAndStatus", { role: t(`role.${holder.role}`), status: t(`people.status.${holder.status}`) })}
        </p>
      </div>
      {pcs.length > 0 && (
        <ul className="flex flex-col gap-1 text-ink-2 text-xs">
          {pcs.map((pc) => (
            <li key={pc.device_id} className="wrap-anywhere">
              {t(`people.pc.${pc.status}`)} <span className="font-mono">{pc.device_id}</span>
            </li>
          ))}
        </ul>
      )}
      {holder.status !== "revoked" && (
        <details>
          <summary
            aria-describedby={rowId}
            className="flex min-h-[var(--control-min-h)] w-fit cursor-pointer items-center font-medium text-sm underline underline-offset-2"
          >
            {t("people.manage")}
          </summary>
          <div className="flex flex-col gap-4 py-2">
            <form
              className="flex flex-wrap items-end gap-3"
              onSubmit={(event: FormEvent) => {
                event.preventDefault();
                rename.mutate();
              }}
            >
              <Field label={t("people.renameLabel", { person })}>
                <TextInput required maxLength={160} value={name} onChange={(event) => setName(event.target.value)} />
              </Field>
              <Button type="submit" disabled={rename.isPending}>
                {t("people.renameButton")}
              </Button>
            </form>
            {team && (
              <>
                <div className="flex flex-wrap items-end gap-3">
                  <Field label={t("people.successorLabel", { person })} hint={t("people.successorHint")}>
                    <TextInput
                      maxLength={160}
                      value={successor}
                      onChange={(event) => setSuccessor(event.target.value)}
                    />
                  </Field>
                  <ConfirmButton
                    title={t("people.reassignTitle", { person })}
                    body={t("people.reassignBody", { person, successor: successor.trim() })}
                    confirmLabel={t("people.reassignButton")}
                    onConfirm={() => reassign.mutate()}
                    disabled={reassign.isPending || successor.trim() === ""}
                  >
                    {t("people.reassignButton")}
                  </ConfirmButton>
                </div>
                <div className="flex flex-wrap items-center gap-3">
                  {pcs
                    .filter((pc) => pc.status === "active")
                    .map((pc) => (
                      <ConfirmButton
                        key={pc.device_id}
                        title={t("people.inactiveTitle", { person })}
                        body={t("people.inactiveBody", { person, device: pc.device_id })}
                        confirmLabel={t("people.inactiveButton")}
                        onConfirm={() => deactivate.mutate(pc)}
                        disabled={deactivate.isPending}
                        describedBy={rowId}
                      >
                        {t("people.inactiveButton")}
                      </ConfirmButton>
                    ))}
                  <ConfirmButton
                    title={t("people.revokeTitle", { person })}
                    body={t("people.revokeBody", { person })}
                    confirmLabel={t("people.revokeButton")}
                    onConfirm={() => revoke.mutate()}
                    disabled={revoke.isPending}
                    describedBy={rowId}
                  >
                    {t("people.revokeButton")}
                  </ConfirmButton>
                </div>
              </>
            )}
          </div>
        </details>
      )}
    </li>
  );
}

const SOMEONE_NEW = "new";
const NEW_ROLES = ["department_lead", "bid_manager"] as const;

/** Adds the PC of someone new, or another PC for someone already listed, whose old PC it replaces. */
function AddPcForm({ holders, outcome }: { holders: Holder[]; outcome: Outcome }) {
  const { t } = useTranslation();
  const api = useApi();
  const errorId = useId();
  const nameOf = useNameOf();
  const [who, setWho] = useState(SOMEONE_NEW);
  const [person, setPerson] = useState("");
  const [role, setRole] = useState<(typeof NEW_ROLES)[number]>("department_lead");
  const [publicKeys, setPublicKeys] = useState("");
  const [code, setCode] = useState("");
  const [problem, setProblem] = useState<{ field: "person" | "keys" | "code" | "all"; message: string } | null>(null);
  const listed = holders.find((holder) => holder.key_id === who);
  const add = useMutation({
    mutationFn: (fingerprintCode: CodeSymbols) =>
      api.addDirectoryDevice({
        publicKeys: publicKeys.trim(),
        keyId: listed?.key_id ?? null,
        person: listed ? null : person.trim(),
        role: listed?.role ?? role,
        fingerprintCode,
      }),
    onSuccess: () => {
      outcome.done(t("people.added", { person: listed ? nameOf(listed) : person.trim() }));
      setProblem(null);
      setWho(SOMEONE_NEW);
      setPerson("");
      setPublicKeys("");
      setCode("");
    },
    onError: (error) => {
      const refused = error instanceof CoreRefusal ? error.code : null;
      if (refused === "conflict") setProblem({ field: "person", message: t("people.problem.nameTaken") });
      else if (refused === "code_mistyped") setProblem({ field: "code", message: t("people.problem.code") });
      else if (refused === "code_mismatch") setProblem({ field: "code", message: t("people.problem.mismatch") });
      else if (refused === "refused") setProblem({ field: "all", message: t("people.problem.full") });
      else if (refused === "unavailable") setProblem({ field: "all", message: t("people.failed") });
      else setProblem({ field: "all", message: t("people.problem.add") });
    },
  });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const symbols = CodeSymbols.safeParse(code);
    if (!listed && person.trim() === "") setProblem({ field: "person", message: t("people.problem.name") });
    else if (publicKeys.trim() === "") setProblem({ field: "keys", message: t("people.problem.keys") });
    else if (!symbols.success) setProblem({ field: "code", message: t("people.problem.code") });
    else {
      setProblem(null);
      add.mutate(symbols.data);
    }
  };
  const refusedBy = (field: "person" | "keys" | "code") => (problem?.field === field ? errorId : undefined);
  return (
    <form noValidate className="flex flex-col gap-3 border-rule-strong border-t pt-4" onSubmit={submit}>
      <h3 className="font-semibold text-sm">{t("people.addTitle")}</h3>
      <p className="max-w-[var(--prose-measure)] text-sm">{t("people.addBody")}</p>
      <div className="grid gap-3 sm:grid-cols-2">
        <Field label={t("people.whoLabel")}>
          <SelectInput value={who} onChange={(event) => setWho(event.target.value)}>
            <option value={SOMEONE_NEW}>{t("people.someoneNew")}</option>
            {holders
              .filter((holder) => holder.role !== "authority" && holder.status !== "revoked")
              .map((holder) => (
                <option key={holder.key_id} value={holder.key_id}>
                  {t("people.replacesPcOf", { person: nameOf(holder) })}
                </option>
              ))}
          </SelectInput>
        </Field>
        {!listed && (
          <>
            <Field label={t("people.nameLabel")} refusedBy={refusedBy("person")}>
              <TextInput maxLength={160} value={person} onChange={(event) => setPerson(event.target.value)} />
            </Field>
            <Field label={t("people.roleLabel")}>
              <SelectInput value={role} onChange={(event) => setRole(event.target.value as typeof role)}>
                {NEW_ROLES.map((option) => (
                  <option key={option} value={option}>
                    {t(`role.${option}`)}
                  </option>
                ))}
              </SelectInput>
            </Field>
          </>
        )}
      </div>
      <Field label={t("people.keysLabel")} hint={t("people.keysHint")} refusedBy={refusedBy("keys")}>
        <TextArea
          rows={4}
          spellCheck={false}
          value={publicKeys}
          onChange={(event) => setPublicKeys(event.target.value)}
          className="w-full font-mono text-xs"
        />
      </Field>
      <Field label={t("people.codeLabel")} hint={t("people.codeHint")} refusedBy={refusedBy("code")}>
        <CodeInput
          autoCapitalize="characters"
          value={code}
          onChange={(event) => setCode(event.target.value)}
          className="w-full max-w-md tracking-wider"
        />
      </Field>
      <div>
        <Button type="submit" disabled={add.isPending}>
          {t("people.addButton")}
        </Button>
      </div>
      <InlineAlert id={errorId} message={problem?.message ?? null} />
    </form>
  );
}

/** Every key holder with the PCs they use, and what the Authority can change about them (UC-13, UC-16). */
export function PeoplePanel() {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [{ data: ring }, { data: directory }] = useSuspenseQueries({
    queries: [
      { queryKey: ["key-ring"], queryFn: () => api.keyRingView() },
      { queryKey: ["directory"], queryFn: () => api.directoryView() },
    ],
  });
  const outcome: Outcome = {
    done: (message) => {
      setErrorMsg(null);
      setNotice(message);
      for (const queryKey of [["key-ring"], ["directory"], ["session"], ["desk"]])
        void queryClient.invalidateQueries({ queryKey });
    },
    failed: () => {
      setNotice(null);
      setErrorMsg(t("people.failed"));
    },
  };
  const sign = useMutation({
    mutationFn: () => api.signDirectory(),
    onSuccess: ({ serial, signed }) => {
      download(`koteviq-directory-${serial}.json`, "application/json", signed);
      outcome.done(t("people.signed"));
    },
    onError: outcome.failed,
  });
  return (
    <Panel title={t("people.title")}>
      <ul>
        {ring.holders.map((holder) => (
          <Person
            key={holder.key_id}
            holder={holder}
            pcs={directory.devices.filter((pc) => pc.key_id === holder.key_id)}
            outcome={outcome}
          />
        ))}
      </ul>
      <AddPcForm holders={ring.holders} outcome={outcome} />
      <div className="flex flex-col gap-3 border-rule-strong border-t pt-4">
        <h3 className="font-semibold text-sm">{t("people.signTitle")}</h3>
        <p className="max-w-[var(--prose-measure)] text-sm">{t("people.signBody")}</p>
        <div>
          <Button onClick={() => sign.mutate()} disabled={sign.isPending}>
            {t("people.signButton")}
          </Button>
        </div>
        <dl className="flex flex-col gap-1">
          <dt className="font-medium text-ink-2 text-xs">{t("people.authorityCode")}</dt>
          <dd className="wrap-anywhere font-mono text-lg tracking-wider">{directory.authority_code}</dd>
          <dd className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t("people.authorityCodeHelp")}</dd>
        </dl>
      </div>
      <PanelFeedback notice={notice} error={errorMsg} />
    </Panel>
  );
}
