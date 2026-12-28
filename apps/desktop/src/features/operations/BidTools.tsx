import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { useTranslation } from "react-i18next";
import type { LayoutCheck, MailHit, TenderId, WinDraft } from "../../bindings/schema";
import { useApi, useSession } from "../../shared/core";
import { asLanguage, formatCount, formatNames } from "../../shared/i18n/format";
import { Button } from "../../shared/ui/button";
import { Disclosure } from "../../shared/ui/disclosure";
import { CheckboxField, Field, TextInput } from "../../shared/ui/field";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";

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
  const { t } = useTranslation();
  return (
    <div className="flex flex-col gap-3">
      <p className="max-w-[var(--prose-measure)] text-sm">{draft.summary}</p>
      <Lines items={draft.themes} />
      {draft.sources.length > 0 && (
        <>
          <h4 className="font-semibold text-sm">{t("operations.tools.win.sources")}</h4>
          <Lines items={draft.sources} />
        </>
      )}
    </div>
  );
}

const LAYOUT_RULES = ["page_limit", "file_naming", "required_form", "library"] as const;

function LayoutRules({ tenderId }: { tenderId: TenderId }) {
  const { t } = useTranslation();
  const api = useApi();
  const check = useMutation({ mutationFn: () => api.layoutCheck({ tenderId }) });
  return (
    <Disclosure title={t("operations.tools.layout.title")}>
      <Body>{t("operations.tools.layout.body")}</Body>
      <Button onClick={() => check.mutate()} disabled={check.isPending}>
        {t("operations.tools.layout.button")}
      </Button>
      <div role="status">{check.data && <LayoutFindings {...check.data} />}</div>
      <InlineAlert message={check.isError ? t("operations.tools.failed") : null} />
    </Disclosure>
  );
}

function LayoutFindings({ findings, unread, has_every_file }: LayoutCheck) {
  const { t, i18n } = useTranslation();
  const isAuthority = useSession().role === "authority";
  const sections = formatNames(
    unread.map((department) => t(`department.${department}`)),
    asLanguage(i18n.language),
  );
  const isWhole = unread.length === 0 && has_every_file;
  return (
    <div className="flex max-w-[var(--prose-measure)] flex-col gap-2">
      {unread.length > 0 && <p className="text-sm">{t("operations.tools.layout.unread", { sections })}</p>}
      {!has_every_file && <p className="text-sm">{t("operations.tools.layout.filesElsewhere")}</p>}
      {findings.length > 0 && <FindingList findings={findings} />}
      {findings.length === 0 && isWhole && <p className="text-sm">{t("operations.tools.layout.clean")}</p>}
      {!isAuthority && <p className="text-sm">{t("operations.tools.layout.libraryElsewhere")}</p>}
    </div>
  );
}

function FindingList({ findings }: Pick<LayoutCheck, "findings">) {
  const { t } = useTranslation();
  return (
    <dl className="flex flex-col gap-2 text-sm">
      {findings.map(({ rule, detail }) => {
        const known = LAYOUT_RULES.find((name) => name === rule);
        return (
          <div key={`${rule}-${detail}`}>
            <dt className="font-semibold">{known ? t(`operations.tools.layout.rule.${known}`) : rule}</dt>
            <dd lang="en">{detail}</dd>
          </div>
        );
      })}
    </dl>
  );
}

/** The signed Reference Library on this PC (FR-94). */
function ReferenceLibrary() {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const queryClient = useQueryClient();
  const queryKey = ["installed-library"];
  const { data } = useQuery({ queryKey, queryFn: () => api.installedLibrary() });
  const install = useMutation({
    mutationFn: () => api.installLibraryFile(),
    // Null when the person closed the file dialog.
    onSuccess: (installed) => installed && queryClient.setQueryData(queryKey, installed),
  });
  return (
    <Disclosure title={t("operations.tools.library.title")}>
      <Body>{t("operations.tools.library.body")}</Body>
      <div role="status" className="flex flex-col gap-2">
        {data && (
          <>
            <p className="text-sm">
              {data.version === 0
                ? t("operations.tools.library.none")
                : t("operations.tools.library.installed", { version: formatCount(data.version, lng) })}
            </p>
            <Lines items={data.sources.map((source) => t("operations.tools.library.source", source))} />
          </>
        )}
      </div>
      <Button onClick={() => install.mutate()} disabled={install.isPending}>
        {t("operations.tools.library.button")}
      </Button>
      <InlineAlert message={install.isError ? t("operations.tools.library.refused") : null} />
    </Disclosure>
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
          <div key={`${hit.subject}-${hit.excerpt}`}>
            <dt className="font-semibold">{hit.subject}</dt>
            <dd className="wrap-anywhere">{hit.excerpt}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

/** Words that come back in the debriefs of won and lost tenders, from the tenth closed one on (FR-51). */
function LearnedPhrases() {
  const { t } = useTranslation();
  const api = useApi();
  const { data } = useQuery({ queryKey: ["learning"], queryFn: () => api.learning() });
  const words = (phrases: string[]) => (phrases.length > 0 ? phrases.join(", ") : t("operations.tools.learning.none"));
  return (
    <Disclosure title={t("operations.tools.learning.title")}>
      <Body>{t("operations.tools.learning.body")}</Body>
      {data?.ready === false && <p className="text-sm">{t("operations.tools.learning.wait")}</p>}
      {data?.ready && (
        <dl className="grid gap-3 text-sm sm:grid-cols-2">
          <div>
            <dt className="font-semibold">{t("operations.tools.learning.won")}</dt>
            <dd>{words(data.win_phrases)}</dd>
          </div>
          <div>
            <dt className="font-semibold">{t("operations.tools.learning.lost")}</dt>
            <dd>{words(data.loss_phrases)}</dd>
          </div>
        </dl>
      )}
    </Disclosure>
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
        <LearnedPhrases />
        {isAuthority && <ReferenceLibrary />}
      </div>
    </Panel>
  );
}
