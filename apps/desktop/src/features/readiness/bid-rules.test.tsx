import { screen, within } from "@testing-library/react";
import userEvent, { type UserEvent } from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { createApi } from "../../bindings/api";
import {
  ids,
  type MemoryWorld,
  memoryCore,
  recomputeWorldReadiness,
  releaseSampleBid,
  sampleWorld,
} from "../../bindings/memory";
import { componentName, names, readComponents } from "../../bindings/sample-components";
import type { ReqId, TenderId } from "../../bindings/schema";
import { expectNoAxeViolations, openTask, renderApp } from "../../test/render";
import { entriesOf } from "./BidRulesPanel";

const READINESS = `/tenders/${ids.tender}/readiness`;
const POLISH = `/tenders/${ids.tender}/final-polish`;
const DESK = `/tenders/${ids.tender}/desk`;

const rules = () => screen.findByRole("region", { name: "Rules of this bid" });
const register = () => screen.findByRole("region", { name: "Mandatory gates" });

async function gateRow(words: string): Promise<HTMLElement> {
  const table = within(await register());
  const row = (await table.findByText(words)).closest("tr");
  if (!row) throw new Error(`no row for ${words}`);
  return row;
}

function bidManagerWorld(): MemoryWorld {
  const world = sampleWorld();
  world.session = { ...world.session, key_id: ids.key.bidManager, person: "Ibrahim Sule", role: "bid_manager" };
  return world;
}

async function choose(user: UserEvent, task: Awaited<ReturnType<typeof openTask>>, clause: RegExp, reason: string) {
  const option = task.getByRole<HTMLOptionElement>("option", { name: clause });
  await user.selectOptions(task.getByLabelText("Requirement"), option);
  await user.type(task.getByLabelText("Your reason"), reason);
}

describe("The rules of a bid", () => {
  it("fr_95_the_authority_changes_the_rule_and_lists_what_the_bid_cannot_do_without", async () => {
    const user = userEvent.setup();
    await renderApp({ path: READINESS });
    const panel = await rules();
    expect(panel.textContent).toContain("the other requirements score at least 90%");
    expect(within(panel).getByText("Not ready for release")).toBeTruthy();
    expect((await gateRow("The bidder shall hold a valid ISO 45001 certificate.")).textContent).toContain(
      "The tender says that failing it loses the bid.",
    );

    const task = await openTask(user, "Change the rules");
    await user.click(task.getByRole("radio", { name: /all requirements together reach the least score/ }));
    const least = task.getByLabelText<HTMLInputElement>("Least score, in percent");
    expect(least.value).toBe("90");
    await user.type(
      task.getByLabelText("Components that the bid cannot do without"),
      "Tax clearance certificate\nBid bond; bid security",
    );
    await user.click(task.getByRole("button", { name: "Save the rules" }));

    expect(await task.findByText(/^The rules are saved\./)).toBeTruthy();
    expect(panel.textContent).toContain("all its requirements together score at least 90%");
    expect(panel.textContent).toContain("Mandatory for this bid: Tax clearance certificate and Bid bond.");
    expect(panel.textContent).toContain("No requirement that KotevIQ read from this tender names Bid bond.");
    const tax = await gateRow("Provide tax clearance certificates for the last three years.");
    expect(tax.textContent).toContain("The clause names “Tax clearance certificate”");
    expect(tax.textContent).toContain("Open");

    const history = await openTask(user, "Who changed the rules");
    expect(history.getByText(/^Ngozi Eze, /)).toBeTruthy();
  });

  it("fr_41_lines_that_share_a_name_become_one_component_and_the_form_shows_what_was_kept", async () => {
    const user = userEvent.setup();
    await renderApp({ path: READINESS });
    const task = await openTask(user, "Change the rules");
    const list = task.getByLabelText<HTMLTextAreaElement>("Components that the bid cannot do without");
    await user.type(list, "; Bid bond\nTax clearance certificate\nBid bonds; caution de soumission");
    await user.click(task.getByRole("button", { name: "Save the rules" }));
    expect(await task.findByText(/^The rules are saved\./)).toBeTruthy();
    expect(list.value).toBe("Bid bond; caution de soumission\nTax clearance certificate");
    expect((await rules()).textContent).toContain("Mandatory for this bid: Bid bond and Tax clearance certificate.");
  });

  it("fr_41_a_list_copied_with_its_row_numbers_keeps_the_names_alone", async () => {
    const user = userEvent.setup();
    await renderApp({ path: READINESS });
    const task = await openTask(user, "Change the rules");
    const box = task.getByLabelText<HTMLTextAreaElement>("Components that the bid cannot do without");
    await user.click(box);
    await user.paste("1\tBid bond\n2.\tTax clearance certificate\n3) Site visit");
    await user.click(task.getByRole("button", { name: "Save the rules" }));
    await task.findByText(/^The rules are saved\./);
    expect(box.value).toBe("Bid bond\nTax clearance certificate\nSite visit");
  });

  it.each([
    ["a table with a header and an owner", "No.\tDocument\tOwner\n1\tBid bond\tFinance\n2\tCV\tHR", ["Bid bond", "CV"]],
    ["a table without numbers", "Bid bond\tFinance\nSite visit\tHSE", ["Bid bond", "Site visit"]],
    ["lines that count up", "1 Bid bond\n2 - Site visit\n3 Form 5", ["Bid bond", "Site visit", "Form 5"]],
    [
      "numbers that belong to the name",
      "3 years of audited accounts\n2 references",
      ["3 years of audited accounts", "2 references"],
    ],
    ["one line and empty ones", "\n 5 references \n\t\n", ["5 references"]],
    ["a typed line above a table", "Bid bond\n1\tTax form\n2\tSite visit", ["Bid bond", "Tax form", "Site visit"]],
    [
      "other words in the next cell",
      "1\tBid bond;\tbid security\tFinance\n2\tCV\tHR",
      ["Bid bond; bid security", "CV"],
    ],
  ])("fr_41_reads_%s", (_, pasted, components) => {
    expect(entriesOf(pasted)).toEqual(components);
  });

  it("fr_41_the_form_of_a_bid_without_rules_starts_with_those_of_the_last_bid", async () => {
    const user = userEvent.setup();
    const world = sampleWorld();
    const release = { kind: "others", at_least_bp: 8_500 } as const;
    world.desk.rules.from_last_bid = { release, components: ["Bid bond", "Site visit"] };
    await renderApp({ path: READINESS, world });
    const panel = await rules();
    expect(panel.textContent).toContain("The form below starts with those of your last bid.");
    const task = await openTask(user, "Change the rules");
    const box = task.getByLabelText<HTMLTextAreaElement>("Components that the bid cannot do without");
    expect(box.value).toBe("Bid bond\nSite visit");
    expect(task.getByLabelText<HTMLInputElement>("Least score, in percent").value).toBe("85");
    await user.type(box, "\nTax form");
    await user.click(task.getByRole("button", { name: "Save the rules" }));
    await task.findByText(/^The rules are saved\./);
    expect(world.desk.rules.components).toEqual(["Bid bond", "Site visit", "Tax form"]);
    expect(panel.textContent).not.toContain("your last bid");
  });

  it("fr_41_says_why_the_core_refused_the_rules_and_keeps_what_was_typed", async () => {
    const user = userEvent.setup();
    await renderApp({ path: READINESS });
    const task = await openTask(user, "Change the rules");
    const list = task.getByLabelText<HTMLTextAreaElement>("Components that the bid cannot do without");
    await user.type(list, "9001");
    await user.click(task.getByRole("button", { name: "Save the rules" }));
    expect((await task.findByRole("alert")).textContent).toContain("The rules were not saved.");
    expect(list.getAttribute("aria-invalid")).toBe("true");
    expect(list.value).toBe("9001");
  });

  it("fr_41_what_the_person_types_while_the_rules_are_saved_stays", async () => {
    const user = userEvent.setup();
    let answer: () => void = () => undefined;
    const held = new Promise<void>((resolve) => {
      answer = resolve;
    });
    await renderApp({
      path: READINESS,
      around: (transport) => async (command, args) => {
        if (command === "set_bid_rules" || command === "rule_on_gate") await held;
        return transport(command, args);
      },
    });
    const task = await openTask(user, "Change the rules");
    const list = task.getByLabelText<HTMLTextAreaElement>("Components that the bid cannot do without");
    await user.type(list, "Bid bond");
    await user.click(task.getByRole("button", { name: "Save the rules" }));
    await user.type(list, "\nSite visit");
    const gate = await openTask(user, "Make a requirement a gate");
    await choose(user, gate, /8\.3\.4/, "The buyer asked for it");
    await user.click(gate.getByRole("button", { name: "Make it a gate" }));
    // A space alone: the person is about to go on.
    await user.type(gate.getByLabelText("Your reason"), " ");

    answer();
    expect(await task.findByText(/^The rules are saved as they were when you pressed the button\./)).toBeTruthy();
    expect(list.value).toBe("Bid bond\nSite visit");
    expect(await gate.findByText("Clause 8.3.4 is now a mandatory gate.")).toBeTruthy();
    expect(gate.getByLabelText<HTMLTextAreaElement>("Your reason").value).toBe("The buyer asked for it ");

    await user.click(task.getByRole("button", { name: "Save the rules" }));
    expect(await task.findByText("The rules are saved.", { exact: false })).toBeTruthy();
    expect(list.value).toBe("Bid bond\nSite visit");
  });

  it("fr_41_the_bid_manager_makes_a_requirement_a_gate_and_takes_none_away", async () => {
    const user = userEvent.setup();
    await renderApp({ path: READINESS, world: bidManagerWorld() });
    await rules();
    expect(screen.queryByRole("heading", { name: "Change the rules" })).toBeNull();
    expect(screen.queryByRole("heading", { name: "Say that a requirement is not a gate" })).toBeNull();

    const task = await openTask(user, "Make a requirement a gate");
    await choose(user, task, /8\.3\.4/, "The buyer asked for it at the site visit");
    await user.click(task.getByRole("button", { name: "Make it a gate" }));
    expect(await task.findByText("Clause 8.3.4 is now a mandatory gate.")).toBeTruthy();
    const row = await gateRow("Provide tax clearance certificates for the last three years.");
    expect(row.textContent).toMatch(/Ibrahim Sule made it a gate on .*: The buyer asked for it at the site visit/);
  });

  it("fr_41_a_gate_that_the_authority_takes_away_stays_in_the_register_with_the_reason", async () => {
    const user = userEvent.setup();
    await renderApp({ path: READINESS });
    const task = await openTask(user, "Say that a requirement is not a gate");
    await choose(user, task, /8\.2\.1/, "The buyer waived it in Addendum 1");
    await user.click(task.getByRole("button", { name: "Take the gate away" }));
    expect(await task.findByText("Clause 8.2.1 is no longer a mandatory gate.")).toBeTruthy();
    const row = await gateRow("Submit a Nigerian Content Plan approved by the regulator.");
    expect(row.textContent).toContain("The buyer waived it in Addendum 1");
    expect(within(row).getByText("Not a gate")).toBeTruthy();
    expect((await register()).textContent).toContain("1 open of 2");
  });

  it("fr_95_a_score_below_the_rule_keeps_a_bid_with_closed_gates_from_being_released", async () => {
    const world = sampleWorld();
    for (const req of world.desk.requirements.filter((q) => q.pass_fail)) {
      req.status = "met";
      req.override_reason = "Seen on file";
    }
    recomputeWorldReadiness(world);
    expect(world.finalPolish).toMatchObject({ open_gates: 0, good: true, rule: { at_least_bp: 9_000 } });
    const { unmount } = await renderApp({ path: POLISH, world });
    expect(screen.getByRole("button", { name: "Approve & Release bid" })).toHaveProperty("disabled", true);
    expect(
      screen.getByText(/The other requirements score 83%, and the rules of this bid ask for 90%\./).textContent,
    ).toContain("It is a good bid, but not a ready one yet.");
    expect(screen.getByText("GOOD, NOT READY")).toBeTruthy();
    unmount();

    world.desk.readiness.rule = { kind: "others", at_least_bp: 8_000 };
    recomputeWorldReadiness(world);
    await renderApp({ path: POLISH, world });
    expect(screen.getByRole("button", { name: "Approve & Release bid" })).toHaveProperty("disabled", false);
  });

  it("fr_41_the_release_names_a_component_that_no_clause_names_and_does_not_wait_for_it", async () => {
    const world = sampleWorld();
    world.finalPolish.not_in_tender = ["Bid bond"];
    world.finalPolish.ready = true;
    world.finalPolish.blocked = false;
    world.finalPolish.open_gates = 0;
    world.finalPolish.overall_band = "go";
    await renderApp({ path: POLISH, world });
    expect(screen.getByText(/^No requirement that KotevIQ read from this tender names Bid bond\./)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Approve & Release bid" })).toHaveProperty("disabled", false);
  });

  it.each([
    ["overall", "Overall readiness"],
    ["others", "Readiness without the gates"],
  ] as const)(
    "fr_95_the_desk_and_the_readiness_screen_lead_with_the_score_that_the_%s_rule_asks_for",
    async (kind, label) => {
      const world = sampleWorld();
      world.desk.readiness.rule = { kind, at_least_bp: 8_000 };
      recomputeWorldReadiness(world);
      const { basis_points: all, others_basis_points: others } = world.desk.readiness;
      expect(all).not.toBe(others);
      const percent = `${Math.floor(((kind === "overall" ? all : others) ?? 0) / 100)}%`;
      const { unmount } = await renderApp({ path: DESK, world });
      expect((await screen.findByText(label, { selector: "dt" })).closest("div")?.textContent).toContain(percent);
      unmount();
      await renderApp({ path: READINESS, world });
      expect((await screen.findByText(label)).parentElement?.textContent).toBe(`${label}${percent}`);
    },
  );

  it.each([
    ["en", "Change the rules", "Make a requirement a gate"],
    ["fr", "Modifier les règles", "Faire d’une exigence une condition obligatoire"],
  ] as const)("the_open_forms_pass_axe_and_miss_no_text_in_%s", async (language, change, make) => {
    const user = userEvent.setup();
    const world = sampleWorld();
    world.desk.rules = {
      components: ["Bid bond"],
      not_in_tender: ["Bid bond"],
      changes: [
        {
          rules: { release: { kind: "others", at_least_bp: 8_000 }, components: ["Bid bond"] },
          changed_by: ids.key.authority,
          changed_at: 1,
        },
      ],
      from_last_bid: null,
    };
    world.desk.readiness.rule = { kind: "others", at_least_bp: 8_000 };
    recomputeWorldReadiness(world);
    const { missingKeys } = await renderApp({ path: READINESS, language, world });
    await openTask(user, change);
    await openTask(user, make);
    await expectNoAxeViolations();
    expect(missingKeys).toEqual([]);
  });
});

describe("A section with gates alone", () => {
  it("fr_41_says_that_its_bar_shows_the_gates_under_the_dual_rule", async () => {
    const world = sampleWorld();
    world.desk.readiness.rule = { kind: "others", at_least_bp: 8_000 };
    for (const req of world.desk.requirements) if (req.section_id === ids.section.hse) req.pass_fail = true;
    recomputeWorldReadiness(world);
    await renderApp({ path: DESK, world });
    const row = (await screen.findByRole("rowheader", { name: /^HSE/ })).closest("tr");
    expect(row?.textContent).toContain("Only gates, so the bar shows them");
  });
});

describe("The history of the score", () => {
  it.each([
    ["the_others", false, /^Score without the gates over time/],
    ["everything_where_only_gates_count", true, /^Score of all requirements over time/],
  ])("fr_42_names_the_score_of_%s", async (_, onlyGates, caption) => {
    const world = sampleWorld();
    world.desk.readiness.rule = { kind: "others", at_least_bp: 8_000 };
    for (const req of world.desk.requirements) if (onlyGates) req.pass_fail = true;
    recomputeWorldReadiness(world);
    await renderApp({ path: READINESS, world });
    expect(await screen.findByRole("img", { name: caption })).toBeTruthy();
  });
});

/** What the core does with a ruling, so that the sample refuses and accepts the same ones. */
describe("The gate rulings of the sample core", () => {
  const rule = (world: MemoryWorld, reqId: string, isGate: boolean) =>
    createApi(memoryCore(world).transport).ruleOnGate({
      tenderId: ids.tender as TenderId,
      reqId: reqId as ReqId,
      isGate,
      reason: "The buyer asked for it",
    });

  it("fr_41_a_gate_goes_on_to_the_latest_words_and_not_over_the_authority", async () => {
    const world = bidManagerWorld();
    const [old, latest] = world.desk.requirements.filter((req) => !req.pass_fail);
    if (!old || !latest) throw new Error("the sample has two requirements that are no gate");
    old.superseded = { replaced_by: latest.req_id };
    await rule(world, old.req_id, true);
    expect(old.gate_ruling).toBeNull();
    expect(latest.gate_ruling?.is_gate).toBe(true);
    await expect(rule(world, old.req_id, true)).rejects.toMatchObject({ code: "not_allowed" });
  });

  it("fr_41_a_gate_can_come_after_the_release_and_none_goes_then", async () => {
    const world = sampleWorld();
    releaseSampleBid(world);
    const target = world.desk.requirements.find((req) => !req.pass_fail);
    if (!target) throw new Error("the sample has a requirement that is no gate");
    await rule(world, target.req_id, true);
    expect(target.gate_ruling?.is_gate).toBe(true);
    await expect(rule(world, target.req_id, false)).rejects.toMatchObject({ code: "refused" });
  });
});

/** The same cases as in `crates/kotev-domain/src/gates.rs`, so the sample shows what the core would do. */
describe("The components of the sample core", () => {
  it.each([
    ["Tax clearance certificate", "Tax Clearance Certificates for 2024 to 2026 shall be attached.", true],
    ["ISO 9001 certificate", "A valid ISO 9001:2015 certificate must be provided.", true],
    ["ISO 9001 certificate", "The bidder shall hold a certificate to ISO 9001.", true],
    ["Bid bond; caution de soumission", "La caution de soumission est jointe à l’offre.", true],
    ["Power of attorney", "A notarised Power of Attorney shall accompany the bid.", true],
    ["Insurance policy", "Copies of all insurance policies shall be attached.", true],
    ["CV of key staff", "CVs of the key staff", true],
    ["Procès-verbal de visite", "Les procès-verbaux de visite du site", true],
    ["Bordereau des prix", "Les bordereaux des prix sont signés.", true],
    ["ISO 9001 certificate", "An ISO9001:2015 certificate", true],
    ["Bid security", "Bid security: 2.5% of the price. It shall be attached.", true],
    ["Bid security", "The bid documents and the site security plan", false],
    ["Bid security", "The contractor provides site security. Bid documents stay on site.", false],
    ["Tax clearance", "Customs clearance, tax and duty are included.", false],
    ["ISO 9001 certificate", "A valid ISO 14001 certificate", false],
    ["Form No. 5", "Form No. 5 shall be signed.", true],
    ["Form 5", "The bidder signs Form No. 5.", true],
    ["Tax clearance certificate, last three years", "Tax clearance certificate, last three years", true],
    ["Manufacturers authorization", "The manufacturer's authorization shall be attached.", true],
    ["Health & safety plan", "The Health and Safety Plan of the bidder", true],
    ["Registre de commerce", "Un extrait du registre du commerce", true],
    ["Attestation CNSS", "L’attestation de la CNSS est jointe.", true],
    ["Risk analysis", "Risk analyses shall be submitted.", true],
    ["Analyse des risques", "Les analyses des risques", true],
    ["Price appendix", "The price appendices of each lot", true],
    ["Compliance matrix", "Compliance matrices for each lot", true],
    ["Price index", "The price indexes, or the price indices", true],
    ["Plan de main d'oeuvre", "Le plan de main-d’œuvre", true],
    ["Kestrel form", "The Kestrel™ form", true],
    ["Form 1.1", "The bidder fills in Form 1.1.", true],
    ["Form 1.1", "The bidder fills in Form 1.2.", false],
    ["Form 1.1", "The bidder fills in Form 1.", false],
    ["Bid security", "The Tenderer shall keep all bid documents and security passes on site.", false],
  ])("fr_41_%s_in_%s", (component, clause, found) => {
    expect(names(clause, component)).toBe(found);
  });

  it("fr_41_refuses_a_component_that_says_nothing", () => {
    for (const line of ["a", "9001", "1.", "et 5", ";", "Bid bond; 5"]) expect(readComponents([line])).toBeNull();
    expect(componentName(" Bid bond ; bid security")).toBe("Bid bond");
  });

  it.each([
    [
      ["; Bid  bond ; Tender security", "", "BID BONDS", "Tax clearance"],
      ["Bid bond; Tender security", "Tax clearance"],
    ],
    [
      ["Bid bond", "Tax form", "Tender security", "Tender security; bid bond"],
      ["Bid bond; Tender security", "Tax form"],
    ],
    [
      ["1. Bid bond", "(b) Tax form; ii) tax return", "• Form No. 5", "2.3. A. Site visit, signed"],
      ["Bid bond", "Tax form; tax return", "Form No. 5", "Site visit, signed"],
    ],
  ])("fr_41_keeps_each_component_once_under_every_name (%#)", (entered, kept) => {
    expect(readComponents(entered)).toEqual(kept);
  });
});
