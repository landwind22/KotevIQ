import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import type { HeritageHit, HeritageSearch, Reuse, TenderId } from "../bindings/schema";
import { useApi } from "./core";
import { offersKey } from "./offers";
import { Button } from "./ui/button";
import { Chip, type ChipLook } from "./ui/chip";
import { GoIcon, LockIcon } from "./ui/icons";
import { InlineAlert, StatusRegion } from "./ui/notice";

const HELD: ChipLook = { icon: LockIcon, className: "border-mid bg-mid-wash text-mid" };
const ALLOWED: ChipLook = { icon: GoIcon, className: "border-rule-strong text-ink-2" };

/** What a person allowed for a file decides about each of its passages: a page can name one client more. */
function heldAfter(hit: HeritageHit, { allowed }: Reuse) {
  const is_file_held = hit.flags.some((flag) => !allowed.flags.includes(flag));
  const is_held = is_file_held || hit.other_clients.some((client) => !allowed.clients.includes(client));
  return { is_file_held, is_held };
}

/** What speaks against using a passage again, and the decision to use its file all the same. */
export function ReuseHold({ tenderId, hit }: { tenderId: TenderId; hit: HeritageHit }) {
  const { t } = useTranslation();
  const api = useApi();
  const queryClient = useQueryClient();
  const decide = useMutation({
    // Another passage of the file can be decided at the same time. The later answer has to be the one that shows.
    scope: { id: `reuse/${hit.content_hash}` },
    // What the person saw when they pressed. It can have changed when an earlier decision is through.
    mutationFn: (shown: HeritageHit) =>
      api.allowReuse({
        contentHash: shown.content_hash,
        flags: shown.flags,
        clients: shown.other_clients,
        isAllowed: shown.is_held,
      }),
    onSuccess: async (reuse) => {
      // A search that began before the decision would show the file as it was. It starts again once the decision shows.
      const searches = { queryKey: ["heritage-search"] };
      const running = queryClient.getQueryCache().findAll({ ...searches, fetchStatus: "fetching" });
      await queryClient.cancelQueries(searches);
      queryClient.setQueriesData<HeritageSearch>(
        searches,
        (found) =>
          found && {
            ...found,
            hits: found.hits.map((one) =>
              one.content_hash === reuse.content_hash ? { ...one, ...heldAfter(one, reuse) } : one,
            ),
          },
      );
      for (const { queryKey } of running) void queryClient.refetchQueries({ queryKey, exact: true });
      // A passage that was offered from the file goes or comes back with it.
      void queryClient.invalidateQueries({ queryKey: offersKey(tenderId) });
      void queryClient.invalidateQueries({ queryKey: ["final-polish", tenderId] });
    },
  });
  const why = hit.is_file_held ? "held" : hit.is_held ? "clientHeld" : "allowed";
  const text = t(`workspace.reuse.${why}`);
  const look = hit.is_held ? HELD : ALLOWED;
  return (
    <div className="flex flex-col items-start gap-2">
      <ul aria-label={t("workspace.reuse.flagsLabel")} className="flex flex-wrap gap-2">
        {[
          ...hit.flags.map((flag) => t(`workspace.reuse.flags.${flag}`)),
          ...hit.other_clients.map((name) => t("workspace.reuse.namesClient", { name })),
        ].map((warning) => (
          <li key={warning}>
            <Chip wrap look={look}>
              {warning}
            </Chip>
          </li>
        ))}
      </ul>
      {!decide.isSuccess && <p className="max-w-[var(--prose-measure)]">{text}</p>}
      <StatusRegion message={decide.isSuccess ? text : null} />
      <Button
        aria-label={t(hit.is_held ? "workspace.reuse.allowNamed" : "workspace.reuse.holdBackNamed", {
          name: hit.title,
        })}
        disabled={decide.isPending}
        onClick={() => decide.mutate(hit)}
      >
        {t(hit.is_held ? "workspace.reuse.allow" : "workspace.reuse.holdBack")}
      </Button>
      <InlineAlert message={decide.isError ? t("workspace.reuse.failed") : null} />
    </div>
  );
}
