import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { ids, type MemoryWorld, sampleWorld, unenrolledWorld } from "../../bindings/memory";
import type { ErrorCode } from "../../bindings/schema";
import type { Language } from "../../shared/i18n/format";
import { expectNoAxeViolations, renderApp } from "../../test/render";

const DESK = `/tenders/${ids.tender}/desk`;
const HEARD = "4f7kq 2m9xd r8twb 6hjnp 3cvza 0ye5g 1s";
const SYMBOLS = "4f7kq2m9xdr8twb6hjnp3cvza0ye5g1s";
const BYTES = [123, 34, 118, 34, 58, 49, 125];

const LABELS = {
  en: {
    keys: "This PC's public keys",
    file: "Signed directory file",
    code: "The Authority's code",
    submit: "Pin the Authority's key",
    problem: "There is a problem",
  },
  fr: {
    keys: "Clés publiques de ce PC",
    file: "Fichier de l’annuaire signé",
    code: "Code de l’Autorité",
    submit: "Épingler la clé de l’Autorité",
    problem: "Il y a un problème",
  },
} satisfies Record<Language, Record<string, string>>;

const directoryFile = () => new File([new Uint8Array(BYTES)], "directory.json");
const oversizedFile = () => new File([new Uint8Array(64 * 1024 + 1)], "directory.json");

function refusing(code: ErrorCode): MemoryWorld {
  const world = unenrolledWorld();
  if (world.enrolment) world.enrolment.refusal = code;
  return world;
}

async function open(world: MemoryWorld, language: Language = "en") {
  const app = await renderApp({ world, language });
  await screen.findByLabelText(LABELS[language].keys);
  return app;
}

async function pin({
  file = directoryFile(),
  code = HEARD,
  language = "en",
}: {
  file?: File | null;
  code?: string;
  language?: Language;
} = {}) {
  const user = userEvent.setup();
  const labels = LABELS[language];
  if (file) await user.upload(screen.getByLabelText(labels.file), file);
  if (code) await user.type(screen.getByLabelText(labels.code), code);
  await user.click(screen.getByRole("button", { name: labels.submit }));
}

const summary = (language: Language = "en") => screen.findByRole("region", { name: LABELS[language].problem });
const pinCalls = (calls: { command: string }[]) => calls.filter((c) => c.command === "pin_authority");

describe("enrolling a new PC", () => {
  it("uc_13_a_replacement_authority_pc_lists_itself_from_the_enrolment_screen", async () => {
    const user = userEvent.setup();
    const { core, history } = await renderApp({ world: unenrolledWorld() });
    await screen.findByRole("heading", { level: 1, name: "Enrol this PC" });
    await user.upload(screen.getByLabelText("Last signed directory file"), directoryFile());
    await user.type(screen.getByLabelText("Old Authority fingerprint code"), "4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S");
    await user.type(screen.getByLabelText("First printed share for replacement"), "AAAAA-BBBBB-CCCCC-DDDDD");
    await user.type(screen.getByLabelText("Second printed share for replacement"), "EEEEE-FFFFF-GGGGG-HHHHH");
    await user.click(screen.getByRole("button", { name: "List this PC as the Authority" }));
    await waitFor(() => expect(history.location.pathname).toBe(DESK));
    expect(core.calls.some((call) => call.command === "replace_authority_pc")).toBe(true);
  });

  it("uc_13_an_unenrolled_replacement_pc_can_install_its_licence_from_the_enrolment_screen", async () => {
    const user = userEvent.setup();
    const { core } = await renderApp({ world: unenrolledWorld() });
    await screen.findByRole("heading", { level: 1, name: "Enrol this PC" });
    await user.click(screen.getByRole("button", { name: "Choose and install a signed licence" }));
    expect(await screen.findByText("Licence installed.")).toBeTruthy();
    expect(core.calls.some((call) => call.command === "install_licence_file")).toBe(true);
  });

  it("adr_0015_an_unenrolled_pc_opens_on_the_enrolment_screen_not_the_error_screen", async () => {
    const { history } = await renderApp({ world: unenrolledWorld() });
    expect(await screen.findByRole("heading", { level: 1, name: "Enrol this PC" })).toBeTruthy();
    expect(history.location.pathname).toBe("/enrol");
    expect(screen.queryByText("This screen could not load")).toBeNull();
  });

  it("adr_0015_an_enrolled_pc_never_sees_the_enrolment_screen", async () => {
    const { history } = await renderApp({ world: sampleWorld(), path: "/enrol" });
    await waitFor(() => expect(history.location.pathname).toBe(DESK));
    expect(screen.queryByRole("heading", { name: "Enrol this PC" })).toBeNull();
  });

  it("uc_16_shows_this_pcs_public_keys_and_copies_them_with_a_visible_confirmation", async () => {
    await open(unenrolledWorld());
    const keys = screen.getByLabelText<HTMLTextAreaElement>(LABELS.en.keys);
    expect(JSON.parse(keys.value)).toMatchObject({ device_id: "01900000-0000-7000-8000-00000000005a" });
    expect(screen.getByText("4F7KQ-2M9XD-R8TWB-6HJNP-3CVZA-0YE5G-1S")).toBeTruthy();
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Copy the keys" }));
    expect(await navigator.clipboard.readText()).toBe(keys.value);
    const said = screen.getAllByRole("status").map((status) => status.textContent);
    expect(said).toContain("Copied. Paste the keys into your message to the Authority.");
  });

  it("adr_0015_a_code_typed_as_heard_pins_the_key_and_goes_home", async () => {
    const { history, core } = await open(unenrolledWorld());
    await pin();
    await waitFor(() => expect(history.location.pathname).toBe(DESK));
    expect(pinCalls(core.calls)).toEqual([
      { command: "pin_authority", args: { directory: BYTES, fingerprintCode: SYMBOLS } },
    ]);
  });

  it.each([
    ["code_mistyped", "The code has a typing error. Type it again as the Authority reads it", "code"],
    ["code_mismatch", "Stop. This code is not the code of the Authority key in this file", null],
    ["not_listed", "The directory does not list this PC. Ask the Authority to repeat the registration", "file"],
    ["already_pinned", "follow the guide “How to replace the Authority's PC”", null],
    ["directory_refused", "This file is not a signed device directory, or it changed after", "file"],
    ["unavailable", "KotevIQ could not pin the key. Try again.", null],
  ] as const)(
    "adr_0015_refused_as_%s_shows_its_message_and_recovery_and_focuses_the_summary",
    async (code, text, field) => {
      const { history } = await open(refusing(code));
      await pin();
      const box = await summary();
      expect(box.textContent).toContain(text);
      await waitFor(() => expect(document.activeElement).toBe(box));
      for (const name of ["file", "code"] as const) {
        const invalid = screen.getByLabelText(LABELS.en[name]).getAttribute("aria-invalid") === "true";
        expect(invalid, name).toBe(field === name);
      }
      expect(history.location.pathname).toBe("/enrol");
    },
  );

  it("adr_0015_a_missing_file_a_file_over_64_kib_or_a_short_code_is_refused_before_anything_is_sent", async () => {
    const { core } = await open(unenrolledWorld());
    await pin({ file: null, code: "" });
    expect((await summary()).textContent).toContain("Choose the signed directory file");
    expect((await summary()).textContent).toContain("Type the code the Authority reads aloud");
    await pin({ file: oversizedFile(), code: "4f7kq 2m9xd" });
    expect((await summary()).textContent).toContain("larger than any device directory");
    expect((await summary()).textContent).toContain("The code has a typing error");
    expect(pinCalls(core.calls)).toEqual([]);
  });

  it("adr_0015_the_whole_path_works_from_the_keyboard", async () => {
    const { history } = await open(unenrolledWorld());
    const user = userEvent.setup();
    const keys = screen.getByLabelText(LABELS.en.keys);
    while (document.activeElement !== keys) await user.tab();
    await user.tab();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Copy the keys" }));
    await user.keyboard("{Enter}");
    expect(await screen.findByText(/^Copied\./)).toBeTruthy();
    await user.tab();
    const file = screen.getByLabelText(LABELS.en.file);
    expect(document.activeElement).toBe(file);
    // The operating system's file dialog, which Space opens on the focused input, is not in the page.
    await user.upload(file, directoryFile());
    await user.tab();
    expect(document.activeElement).toBe(screen.getByLabelText(LABELS.en.code));
    await user.keyboard(`${HEARD}{Enter}`);
    await waitFor(() => expect(history.location.pathname).toBe(DESK));
  });

  it.each<Language>(["en", "fr"])("passes axe in %s, before and with a refusal on screen", async (language) => {
    const { missingKeys } = await open(refusing("code_mismatch"), language);
    await expectNoAxeViolations();
    await pin({ language });
    await summary(language);
    await expectNoAxeViolations();
    expect(missingKeys).toEqual([]);
  });
});
