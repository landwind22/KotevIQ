import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useTranslation } from "react-i18next";
import { useArrival } from "../../shared/arrival";
import { useApi, useSession } from "../../shared/core";
import { JoinTenderForm } from "../../shared/join-tender";
import { Panel } from "../../shared/ui/panel";
import { CreateTenderForm } from "./TenderForms";
import { WorkPackPlacePanel } from "./WorkPackPlacePanel";

/** The home screen while no tender is open: what has to be in place before the first one, in order. */
export function NoTenderScreen({ home }: { home: string }) {
  const { t } = useTranslation();
  const api = useApi();
  const { role } = useSession();
  const isAuthority = role === "authority";
  useArrival(t("noTender.title"));
  const { data: directory } = useQuery({
    queryKey: ["directory"],
    queryFn: () => api.directoryView(),
    enabled: isAuthority,
  });
  const colleagues = directory?.devices.filter((pc) => pc.status === "active" && pc.role !== "authority").length ?? 0;
  return (
    <div className="flex max-w-3xl flex-col gap-[var(--screen-gap)]">
      <header className="flex flex-col gap-2">
        <h1 className="font-semibold text-2xl leading-tight">{t("noTender.title")}</h1>
        <p className="max-w-[var(--prose-measure)] text-sm">{t(`noTender.body.${role}`)}</p>
      </header>
      <WorkPackPlacePanel />
      {isAuthority && (
        <Panel title={t("noTender.peopleTitle")}>
          <p className="max-w-[var(--prose-measure)] text-sm">
            {colleagues === 0 ? t("noTender.peopleNone") : t("noTender.peopleListed", { count: colleagues })}
          </p>
          <Link
            to="/organisation"
            className="inline-flex min-h-[var(--control-min-h)] w-fit items-center font-medium text-sm underline underline-offset-2"
          >
            {t("noTender.peopleLink")}
          </Link>
        </Panel>
      )}
      {role !== "department_lead" && (
        <Panel title={t("workpack.createTitle")}>
          <CreateTenderForm />
        </Panel>
      )}
      <Panel title={t("workpack.joinTitle")}>
        <JoinTenderForm home={home} />
      </Panel>
    </div>
  );
}
