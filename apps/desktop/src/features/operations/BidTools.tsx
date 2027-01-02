import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { useTranslation } from "react-i18next";
import type { MailHit, TenderId, WinDraft } from "../../bindings/schema";
import { useApi, useSession } from "../../shared/core";
import { asLanguage, formatNames } from "../../shared/i18n/format";
import { Button } from "../../shared/ui/button";
import { Disclosure } from "../../shared/ui/disclosure";
import { CheckboxField, Field, TextInput } from "../../shared/ui/field";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";
import { LayoutRules } from "./LayoutRules";

function Body({ children }: { children: string }) {
  return <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{children}</p>;
}

function Lines({ items }: { items: readonly string[] }) {
  return (
    <ul className="flex max-w-[var(--prose-measure)] list-disc flex-col gap-1 pl-5 text-sm">
      {items.map((item) => (
        <li key={item}>{item}</li>
      ))}
    </ul>
  );
}

/** Whether leads see that the Authority has their section (FR-87). */
function StatusSwitch() {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const queryKey = ["with-authority-visible"];
  const { data } = useQuery({ queryKey, queryFn: () => api.withAuthorityVisible() });
  const save = useMutation({
    mutationFn: (visible: boolean) => api.setWithAuthorityVisible({ visible }),
    onSuccess: (saved) => queryClient.setQueryData(queryKey, saved),
  });
  const notice = () => {
    if (!save.isSuccess) return null;
    return t(save.data.visible ? "operations.tools.status.on" : "operations.tools.status.off");
  };
  return (
    <Disclosure title={t("operations.tools.status.title")}>
      <Body>{t("operations.tools.status.body")}</Body>
      <CheckboxField
        label={t("operations.tools.status.label")}
        checked={data?.visible ?? true}
        onChange={(visible) => save.mutate(visible)}
        disabled={data === undefined || save.isPending}
      />
      <StatusRegion tone="go" message={notice()} />
      <InlineAlert message={save.isError ? t("operations.tools.failed") : null} />
    </Disclosure>
  );
}

function WinThemes({ tenderId }: { tenderId: TenderId }) {
  const { t } = useTranslation();
  const api = useApi();
  const draft = useMutation({ mutationFn: () => api.draftWinThemes({ tenderId }) });
  return (
    <Disclosure title={t("operations.tools.win.title")}>
      <Body>{t("operations.tools.win.body")}</Body>
      <Button onClick={() => draft.mutate()} disabled={draft.isPending}>
        {t("operations.tools.win.button")}
      </Button>
      <div role="status">{draft.data && <WinThemesDraft draft={draft.data} />}</div>
      <InlineAlert message={draft.isError ? t("operations.tools.failed") : null} />
    </Disclosure>
  );
}

function WinThemesDraft({ draft }: { draft: WinDraft }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const hasDraft = draft.summary !== "" || draft.themes.length > 0;
  const unreadSections = formatNames(
    draft.unread.map((department) => t(`department.${department}`)),
    lng,
  );
  return (
    <div className="flex flex-col gap-3">
      {hasDraft ? (
        <>
          {draft.summary !== "" && <p className="max-w-[var(--prose-measure)] text-sm">{draft.summary}</p>}
          {draft.themes.length > 0 && <Lines items={draft.themes} />}
        </>
      ) : (
        <Body>{t("operations.tools.win.empty")}</Body>
      )}
      {draft.unread.length > 0 && <Body>{t("operations.tools.win.unread", { sections: unreadSections })}</Body>}
      {draft.sources.length > 0 && (
        <>
          <h4 className="font-semibold text-sm">{t("operations.tools.win.sources")}</h4>
          <Lines items={draft.sources} />
        </>
      )}
    </div>
  );
}

function MailboxSearch() {
  const { t } = useTranslation();
  const api = useApi();
  const [query, setQuery] = useState("");
  const search = useMutation({ mutationFn: (words: string) => api.searchMailArchive({ query: words }) });
  return (
    <Disclosure title={t("operations.tools.mail.title")}>
      <Body>{t("operations.tools.mail.body")}</Body>
      <form
        className="flex flex-wrap items-end gap-3"
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          search.mutate(query.trim());
        }}
      >
        <Field label={t("operations.tools.mail.label")} className="min-w-[min(100%,13rem)] flex-1">
          <TextInput
            type="search"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            required
            className="w-full"
          />
        </Field>
        <Button type="submit" disabled={search.isPending}>
          {t("operations.tools.mail.button")}
        </Button>
      </form>
      <div role="status">{search.data && <MailHits hits={search.data} />}</div>
      <InlineAlert message={search.isError ? t("operations.tools.mail.failed") : null} />
    </Disclosure>
  );
}

function MailHits({ hits }: { hits: MailHit[] }) {
  const { t } = useTranslation();
  if (hits.length === 0) return <p className="text-sm">{t("operations.tools.mail.none")}</p>;
  return (
    <div className="flex flex-col gap-2 text-sm">
      <p>{t("operations.tools.mail.found", { count: hits.length })}</p>
      <dl className="flex max-h-96 flex-col gap-2 overflow-y-auto">
        {hits.map((hit) => (
          <div key={`${hit.subject ?? ""}-${hit.excerpt}`}>
            <dt className="font-semibold">{hit.subject ?? t("operations.tools.mail.noSubject")}</dt>
            <dd className="wrap-anywhere">{hit.excerpt}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

/** What helps with this bid now and then, each closed until it is wanted. */
export function BidTools({ tenderId }: { tenderId: TenderId }) {
  const { t } = useTranslation();
  const isAuthority = useSession().role === "authority";
  return (
    <Panel title={t("operations.tools.title")}>
      <div className="flex flex-col">
        <WinThemes tenderId={tenderId} />
        <LayoutRules tenderId={tenderId} />
        {isAuthority && <StatusSwitch />}
        <MailboxSearch />
      </div>
    </Panel>
  );
}
