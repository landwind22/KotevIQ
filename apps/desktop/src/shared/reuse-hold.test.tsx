import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { I18nextProvider } from "react-i18next";
import { expect, it } from "vitest";
import { createApi } from "../bindings/api";
import { ids, memoryCore, sampleWorld } from "../bindings/memory";
import { TenderId } from "../bindings/schema";
import { CoreProvider } from "./core";
import { createI18n } from "./i18n";
import { ReuseHold } from "./reuse-hold";

it("fr_16_a_decision_on_a_file_makes_the_offers_and_suggestions_of_every_tender_out_of_date", async () => {
  const world = sampleWorld();
  const held = world.heritageCorpus.hse[0];
  if (!held) throw new Error("fixture changed");
  held.flags = ["confidential"];
  const { transport } = memoryCore(world);
  const api = createApi(transport);
  const tenderId = TenderId.parse(ids.tender);
  const find = async () => {
    const found = await api.heritageSearch({ tenderId, query: held.title });
    return found.hits.find((hit) => hit.hit_id === held.hit_id);
  };
  await transport("allow_reuse", { contentHash: held.content_hash, flags: [], clients: [], isAllowed: false });
  const hit = await find();
  if (!hit) throw new Error("the search does not find it");

  const queryClient = new QueryClient();
  const lists = ["this tender", "another tender"].flatMap((of) => [
    ["offered-passages", of],
    ["final-polish", of],
  ]);
  for (const queryKey of lists) queryClient.setQueryData(queryKey, {});
  render(
    <I18nextProvider i18n={createI18n("en")}>
      <CoreProvider api={api}>
        <QueryClientProvider client={queryClient}>
          <ReuseHold hit={hit} />
        </QueryClientProvider>
      </CoreProvider>
    </I18nextProvider>,
  );
  await userEvent.setup().click(screen.getByRole("button"));
  await waitFor(() =>
    expect(lists.map((queryKey) => queryClient.getQueryState(queryKey)?.isInvalidated)).toEqual(lists.map(() => true)),
  );
});
