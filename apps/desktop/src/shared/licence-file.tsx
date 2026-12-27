import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { CoreRefusal } from "../bindings/api";
import { useApi } from "./core";
import { Button } from "./ui/button";
import { InlineAlert, StatusRegion } from "./ui/notice";

const REASONS = [
  "no_vendor_key",
  "licence_unreadable",
  "licence_not_genuine",
  "licence_for_another_pc",
  "licence_expired",
] as const;

/** Why the core refused a licence file, or "failed" for any reason that has nothing to do with the file. */
function reasonOf(error: unknown): (typeof REASONS)[number] | "failed" {
  return REASONS.find((reason) => error instanceof CoreRefusal && error.code === reason) ?? "failed";
}

/** Chooses and installs this PC's licence file. The new Authority PC needs it before it has a directory. */
export function LicenceFileButton() {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const [notice, setNotice] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const install = useMutation({
    mutationFn: () => api.installLicenceFile(),
    onSuccess: (installed) => {
      setProblem(null);
      if (installed === null) return;
      queryClient.setQueryData(["licence"], installed);
      setNotice(t("licence.installed"));
    },
    onError: (error) => {
      setNotice(null);
      setProblem(t(`licence.refused.${reasonOf(error)}`));
    },
  });
  return (
    <>
      <Button onClick={() => install.mutate()} disabled={install.isPending}>
        {t("licence.choose")}
      </Button>
      <StatusRegion tone="go" message={notice} />
      <InlineAlert message={problem} />
    </>
  );
}
