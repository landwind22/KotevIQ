import { useMutation } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import type { LayoutCheck, LayoutRule, TenderId } from "../../bindings/schema";
import { useApi } from "../../shared/core";
import { asLanguage, formatCount, formatNames } from "../../shared/i18n/format";
import { Button } from "../../shared/ui/button";
import { Disclosure } from "../../shared/ui/disclosure";
import { InlineAlert } from "../../shared/ui/notice";

const TEXTS = "operations.tools.layout";

/** The format instructions of the tender, and which of them the drafts break (FR-93). */
export function LayoutRules({ tenderId }: { tenderId: TenderId }) {
  const { t } = useTranslation();
  const api = useApi();
  const check = useMutation({ mutationFn: () => api.layoutCheck({ tenderId }) });
  return (
    <Disclosure title={t(`${TEXTS}.title`)}>
      <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t(`${TEXTS}.body`)}</p>
      <Button onClick={() => check.mutate()} disabled={check.isPending}>
        {t(`${TEXTS}.button`)}
      </Button>
      <div role="status">{check.data && <Summary check={check.data} />}</div>
      {check.data && <RuleLists check={check.data} />}
      <InlineAlert message={check.isError ? t("operations.tools.failed") : null} />
    </Disclosure>
  );
}

/** What the check found and what it could not see. Screen readers hear this and not every rule. */
function Summary({ check }: { check: LayoutCheck }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const others = check.rules.length + check.left_out - check.broken;
  const hasDrafts = check.pages > 0 || check.unread.length > 0;
  const sections = formatNames(
    check.unread.map((department) => t(`department.${department}`)),
    lng,
  );
  const places = formatNames(check.other_jurisdictions, lng);
  const lines = [
    check.rules.length === 0 && t(`${TEXTS}.noRule`),
    check.broken > 0 && t(`${TEXTS}.broken`, { count: check.broken }),
    !hasDrafts && t(`${TEXTS}.noDraft`),
    check.pages > 0 && check.broken === 0 && others > 0 && t(`${TEXTS}.noneBroken`),
    others > 0 && t(`${TEXTS}.others`, { count: others }),
    check.left_out > 0 && t(`${TEXTS}.leftOut`, { n: formatCount(check.left_out, lng) }),
    check.unread.length > 0 && t(`${TEXTS}.unread`, { sections }),
    !check.has_every_file && t(`${TEXTS}.filesElsewhere`),
    check.other_jurisdictions.length > 0 &&
      (check.jurisdiction
        ? t(`${TEXTS}.otherPlaces`, { places, place: check.jurisdiction })
        : t(`${TEXTS}.noPlace`, { places })),
  ].filter((line) => line !== false);
  return (
    <div className="flex max-w-[var(--prose-measure)] flex-col gap-2 text-sm">
      {lines.map((line) => (
        <p key={line}>{line}</p>
      ))}
    </div>
  );
}

function RuleLists({ check }: { check: LayoutCheck }) {
  const { t } = useTranslation();
  const lists = [
    { title: t(`${TEXTS}.brokenTitle`), rules: check.rules.filter((rule) => rule.is_broken) },
    { title: t(`${TEXTS}.othersTitle`), rules: check.rules.filter((rule) => !rule.is_broken) },
  ];
  return lists.map(
    ({ title, rules }) =>
      rules.length > 0 && (
        <section key={title} aria-label={title} className="flex flex-col gap-2">
          <h4 className="font-semibold text-sm">{title}</h4>
          <ul className="flex flex-col gap-3">
            {rules.map((rule) => (
              // One sentence can ask for several forms.
              <Rule key={JSON.stringify([rule.asks, rule.found_in, rule.quote])} rule={rule} pages={check.pages} />
            ))}
          </ul>
        </section>
      ),
  );
}

function Rule({ rule, pages }: { rule: LayoutRule; pages: number }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const { asks, found_in, quote, is_broken } = rule;
  const why = () => {
    if (!is_broken) return null;
    if (asks.rule === "page_limit" && asks.at_most !== null) {
      return t(`${TEXTS}.tooLong`, { pages: formatCount(pages, lng), limit: formatCount(asks.at_most, lng) });
    }
    return asks.rule === "required_form" && asks.name !== null ? t(`${TEXTS}.noForm`, { form: asks.name }) : null;
  };
  return (
    <li className="flex max-w-[var(--prose-measure)] flex-col gap-1 text-sm">
      <p className="font-semibold">{t(`${TEXTS}.rule.${asks.rule}`)}</p>
      {is_broken && <p>{why()}</p>}
      <blockquote className="wrap-anywhere border-rule-strong border-l-2 pl-3">{quote}</blockquote>
      <p className="wrap-anywhere text-ink-2 text-xs">
        {found_in.place === "tender"
          ? t(`${TEXTS}.inTender`, { document: found_in.document, page: formatCount(found_in.page, lng) })
          : t(`${TEXTS}.inLibrary`, { source: found_in.source })}
      </p>
    </li>
  );
}
