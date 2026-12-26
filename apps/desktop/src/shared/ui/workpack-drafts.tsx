import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { AuthorityDesk, SectionDraft, TenderId, VersionId } from "../../bindings/schema";
import { useApi, useSession } from "../core";
import { asLanguage, formatCount, formatInstant } from "../i18n/format";
import { Button } from "./button";
import { InlineAlert, StatusRegion } from "./notice";
import { DataTable, ROW_TH_CLASS, TD_CLASS, TH_CLASS } from "./table";

const MAX_SECTION_DRAFT_BYTES = 4 * 1024 * 1024;

type SectionVersionItem = AuthorityDesk["sections"][number]["versions"][number];

/** Encodes a browser `File` (<= 4 MiB) to standard base64 in safe chunks. */
export async function fileToBase64(file: File): Promise<string> {
  if (file.size === 0 || file.size > MAX_SECTION_DRAFT_BYTES) {
    throw new Error("draft_size_out_of_range");
  }
  const bytes = new Uint8Array(await file.arrayBuffer());
  const chunkSize = 0x8000;
  let binary = "";
  for (let offset = 0; offset < bytes.length; offset += chunkSize) {
    const slice = bytes.subarray(offset, offset + chunkSize);
    binary += String.fromCharCode(...slice);
  }
  return btoa(binary);
}

function sniffExtension(bytes: Uint8Array): { ext: string; mime: string } {
  const head = String.fromCharCode(...bytes.subarray(0, 4));
  if (head === "%PDF") return { ext: "pdf", mime: "application/pdf" };
  if (head === "PK\x03\x04") {
    return { ext: "docx", mime: "application/vnd.openxmlformats-officedocument.wordprocessingml.document" };
  }
  return { ext: "txt", mime: "application/octet-stream" };
}

function triggerDraftDownload(draft: SectionDraft): void {
  const binary = atob(draft.content_base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  const { ext, mime } = sniffExtension(bytes);
  const blob = new Blob([bytes], { type: mime });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = `koteviq-${draft.department}-v${draft.seq}.${ext}`;
  link.click();
  URL.revokeObjectURL(url);
}

/** Lists published sealed section versions from the Work Pack with verified decryption download. */
export function SectionVersionsTable({
  tenderId,
  versions,
}: {
  tenderId: TenderId;
  versions: readonly SectionVersionItem[];
}) {
  const { t, i18n } = useTranslation();
  const lng = asLanguage(i18n.language);
  const api = useApi();
  const zone = useSession().time_zone;
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const downloadMutation = useMutation({
    mutationFn: (versionId: VersionId) => api.downloadSectionVersion({ tenderId, versionId }),
    onSuccess: (draft) => {
      setErrorMsg(null);
      triggerDraftDownload(draft);
      setNotice(
        t("workpack.downloadDone", {
          seq: formatCount(draft.seq, lng),
          hash: draft.sha256.slice(0, 12),
          bytes: formatCount(draft.size_bytes, lng),
        }),
      );
    },
    onError: () => {
      setNotice(null);
      setErrorMsg(t("workpack.downloadFailed"));
    },
  });

  if (versions.length === 0) {
    return <p className="text-ink-2 text-sm">{t("workpack.noVersions")}</p>;
  }

  return (
    <div className="flex flex-col gap-2">
      <DataTable caption={t("workpack.versionsHeading")}>
        <thead className="border-rule-strong border-b text-ink-2">
          <tr>
            <th scope="col" className={TH_CLASS}>
              {t("workpack.colVersion")}
            </th>
            <th scope="col" className={TH_CLASS}>
              {t("workpack.colHash")}
            </th>
            <th scope="col" className={TH_CLASS}>
              {t("workpack.colPublishedAt")}
            </th>
            <th scope="col" className={TH_CLASS}>
              {t("workpack.colActions")}
            </th>
          </tr>
        </thead>
        <tbody>
          {[...versions].reverse().map((v) => (
            <tr key={v.version_id} className="border-rule border-b align-middle last:border-b-0">
              <th scope="row" className={`${ROW_TH_CLASS} whitespace-nowrap`}>
                {t("workpack.versionLabel", { seq: formatCount(v.seq, lng) })}
              </th>
              <td className={`${TD_CLASS} font-mono text-ink-2 text-xs`}>{v.version_id.slice(0, 12)}…</td>
              <td className={`${TD_CLASS} whitespace-nowrap text-ink-2 text-xs`}>
                {formatInstant(v.created_at, zone, lng)}
              </td>
              <td className={`${TD_CLASS} whitespace-nowrap`}>
                <Button
                  type="button"
                  disabled={downloadMutation.isPending}
                  onClick={() => downloadMutation.mutate(v.version_id)}
                >
                  {t("workpack.downloadButton")}
                </Button>
              </td>
            </tr>
          ))}
        </tbody>
      </DataTable>
      <StatusRegion tone="go" message={notice} />
      <InlineAlert message={errorMsg} />
    </div>
  );
}
