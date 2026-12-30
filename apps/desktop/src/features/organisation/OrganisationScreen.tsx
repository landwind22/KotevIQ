import { useQuery } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { WorkpackSummary } from "../../bindings/schema";
import { useArrival } from "../../shared/arrival";
import { copyText } from "../../shared/clipboard";
import { useApi, useSession } from "../../shared/core";
import { asLanguage, formatCount } from "../../shared/i18n/format";
import { JoinTenderForm } from "../../shared/join-tender";
import { Button } from "../../shared/ui/button";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";
import { DataTable, ROW_TH_CLASS, TD_CLASS, TH_CLASS } from "../../shared/ui/table";
import { LicencePanel } from "./LicencePanel";
import { OrganisationNamesPanel } from "./OrganisationNamesPanel";
import { PeoplePanel } from "./PeoplePanel";
import { CreateTenderForm } from "./TenderForms";
import { WorkPackPlacePanel } from "./WorkPackPlacePanel";

function TendersPanel({ home }: { home: string }) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const navigate = useNavigate();
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const { data } = useQuery({ queryKey: ["workpacks"], queryFn: () => api.listWorkpacks() });
  const tenders = data?.workpacks ?? [];
  const copyId = (tender: WorkpackSummary) =>
    copyText(tender.tender_id).then(
      () => {
        setErrorMsg(null);
        setNotice(t("workpack.idCopied", { title: tender.title }));
      },
      () => {
        setNotice(null);
        setErrorMsg(t("workpack.idCopyFailed", { id: tender.tender_id }));
      },
    );
  return (
    <Panel title={t("workpack.panelTitle")}>
      {data && tenders.length === 0 && <p className="text-ink-2 text-sm">{t("workpack.none")}</p>}
      {tenders.length > 0 && (
        <DataTable caption={t("workpack.panelTitle")}>
          <thead className="border-rule-strong border-b text-ink-2">
            <tr>
              <th scope="col" className={TH_CLASS}>
                {t("workpack.colTender")}
              </th>
              <th scope="col" className={`${TH_CLASS} text-right`}>
                {t("workpack.colSections")}
              </th>
              <th scope="col" className={TH_CLASS}>
                {t("workpack.colActions")}
              </th>
            </tr>
          </thead>
          <tbody>
            {tenders.map((tender) => (
              <tr key={tender.tender_id} className="border-rule border-b align-middle last:border-b-0">
                <th scope="row" id={`tender-${tender.tender_id}`} className={ROW_TH_CLASS}>
                  <span className="block font-semibold">{tender.title}</span>
                  <span className="block font-normal text-ink-2 text-xs">
                    {t(`polish.tenderStatus.${tender.status}`)}
                  </span>
                </th>
                <td className={`${TD_CLASS} text-right`}>
                  {t("workpack.sectionsPublished", {
                    done: formatCount(tender.published_sections, lng),
                    all: formatCount(tender.total_sections, lng),
                  })}
                </td>
                <td className={TD_CLASS}>
                  <div className="flex flex-wrap items-center gap-2">
                    <Button
                      aria-describedby={`tender-${tender.tender_id}`}
                      onClick={() =>
                        void navigate({ to: `/tenders/$tenderId/${home}`, params: { tenderId: tender.tender_id } })
                      }
                    >
                      {t("workpack.openButton")}
                    </Button>
                    {data?.transport_mode === "hosted_api" && (
                      <Button aria-describedby={`tender-${tender.tender_id}`} onClick={() => void copyId(tender)}>
                        {t("workpack.copyIdButton")}
                      </Button>
                    )}
                  </div>
                </td>
              </tr>
            ))}
          </tbody>
        </DataTable>
      )}
      <StatusRegion tone="go" message={notice} />
      <InlineAlert message={errorMsg} />
    </Panel>
  );
}

/** What belongs to the organisation and to no single tender: its tenders, its people and their PCs. */
export function OrganisationScreen({ home }: { home: string }) {
  const { t } = useTranslation();
  const session = useSession();
  useArrival(t("nav.organisation"));
  return (
    <div className="flex flex-col gap-[var(--screen-gap)]">
      <header className="flex flex-col gap-1">
        <h1 className="font-semibold text-2xl leading-tight">{t("nav.organisation")}</h1>
        <p className="max-w-[var(--prose-measure)] text-ink-2 text-sm">{t(`organisation.intro.${session.role}`)}</p>
      </header>
      <TendersPanel home={home} />
      <div className="grid items-start gap-[var(--screen-gap)] xl:grid-cols-2">
        <Panel title={t("workpack.createTitle")}>
          <CreateTenderForm />
        </Panel>
        <Panel title={t("workpack.joinTitle")}>
          <JoinTenderForm home={home} />
        </Panel>
      </div>
      {session.role === "authority" && <PeoplePanel />}
      <OrganisationNamesPanel />
      <WorkPackPlacePanel />
      <LicencePanel />
    </div>
  );
}
