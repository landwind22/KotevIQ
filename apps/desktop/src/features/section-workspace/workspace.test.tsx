import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { ids, leadWorld } from "../../bindings/memory";
import { expectNoAxeViolations, renderApp } from "../../test/render";

describe("Section workspace", () => {
  it("a_department_lead_lands_on_their_own_section_and_sees_only_its_requirements", async () => {
    await renderApp({ world: leadWorld() });
    expect(await screen.findByRole("heading", { level: 1, name: "HSE section" })).toBeTruthy();
    const list = screen.getByRole("region", { name: "Your requirements" });
    expect(list.textContent).toContain("valid ISO 45001 certificate");
    expect(list.textContent).toContain("project HSE plan");
    expect(list.textContent).toContain("lost-time injury statistics");
    expect(list.textContent).not.toContain("ISO 9001");
    const nav = screen.getByRole("navigation");
    expect(
      within(nav)
        .getAllByRole("link")
        .map((l) => l.textContent),
    ).toEqual(["My section"]);
  });

  it("a_department_lead_cannot_open_the_authority_desk", async () => {
    const { history } = await renderApp({ world: leadWorld(), path: `/tenders/${ids.tender}/desk` });
    await waitFor(() => expect(history.location.pathname).toBe(`/tenders/${ids.tender}/my-section`));
    expect(screen.queryByRole("region", { name: "Action Bucket" })).toBeNull();
  });

  it("shows each requirement's status and opens its source clause and page in one click", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ world: leadWorld() });
    const source = await screen.findByRole("button", {
      name: "Clause 6.2.1, page 21 of ITT Volume 1 - Instructions and Requirements.pdf",
    });
    const row = source.closest("li");
    if (!row) throw new Error("source button outside a requirement");
    expect(within(row).getByText("Met")).toBeTruthy();
    expect(within(row).getByText("Pass/fail")).toBeTruthy();
    await user.click(source);
    expect(core.calls.at(-1)).toEqual({ command: "open_source", args: { docId: ids.doc.itt, page: 21 } });
  });

  it("fr_60_every_external_item_is_labelled_external_with_its_source_jurisdiction_and_date", async () => {
    await renderApp({ world: leadWorld() });
    const external = (await screen.findByText("ISO 45001:2018 clause 6.1 planning guidance")).closest("li");
    if (!external) throw new Error("external item not in a list item");
    expect(within(external).getByText("External")).toBeTruthy();
    expect(external.textContent).toContain("Reference Library");
    expect(external.textContent).toContain("International");
    expect(external.textContent).toContain("effective 12 Mar 2018");
    const own = screen.getByText("HSE plan, Escravos spur line 2025").closest("li");
    if (!own) throw new Error("own-record item not in a list item");
    expect(within(own).queryByText("External")).toBeNull();
    expect(within(own).getByText("Your record")).toBeTruthy();
  });

  it("passes axe and asks for no missing translation, in English and French", async () => {
    for (const language of ["en", "fr"] as const) {
      const { missingKeys, unmount } = await renderApp({ world: leadWorld(), language });
      await screen.findByRole("region", { name: language === "en" ? "Your requirements" : "Vos exigences" });
      await expectNoAxeViolations();
      expect(missingKeys).toEqual([]);
      unmount();
    }
  });
});
