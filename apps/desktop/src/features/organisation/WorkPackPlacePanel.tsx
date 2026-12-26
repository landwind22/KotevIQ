import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useApi } from "../../shared/core";
import { Button } from "../../shared/ui/button";
import { Chip } from "../../shared/ui/chip";
import { AlertIcon, GoIcon } from "../../shared/ui/icons";
import { InlineAlert, StatusRegion } from "../../shared/ui/notice";
import { Panel } from "../../shared/ui/panel";

/** Where this PC keeps Work Packs. A new PC starts on a private folder that nobody else sees. */
export function WorkPackPlacePanel() {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const { data: place } = useQuery({ queryKey: ["work-pack-place"], queryFn: () => api.workPackPlace() });
  const choose = useMutation({
    mutationFn: () => api.chooseWorkPackFolder(),
    onSuccess: (next) => {
      setErrorMsg(null);
      if (next === null) return;
      queryClient.setQueryData(["work-pack-place"], next);
      void queryClient.invalidateQueries({ queryKey: ["sync"] });
      setNotice(t("place.changedNotice", { folder: next.folder_name ?? "" }));
    },
    onError: () => {
      setNotice(null);
      setErrorMsg(t("place.failed"));
    },
  });
  if (!place) return null;
  const alone = place.kind === "private_folder";
  return (
    <Panel
      title={t("place.title")}
      headerAction={
        <Chip
          wrap
          look={
            alone || !place.reachable
              ? { icon: AlertIcon, className: "text-mid bg-mid-wash border-mid" }
              : { icon: GoIcon, className: "text-go bg-go-wash border-go" }
          }
        >
          {place.reachable || alone ? t(`place.state.${place.kind}`) : t("place.unreachable")}
        </Chip>
      }
    >
      <p className="wrap-anywhere max-w-[var(--prose-measure)] text-sm">
        {t(`place.body.${place.kind}`, { folder: place.folder_name ?? "" })}
      </p>
      {place.kind !== "hosted_api" && (
        <div>
          <Button onClick={() => choose.mutate()} disabled={choose.isPending}>
            {t(alone ? "place.choose" : "place.change")}
          </Button>
        </div>
      )}
      <StatusRegion tone="go" message={notice} />
      <InlineAlert message={errorMsg} />
    </Panel>
  );
}
