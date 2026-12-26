import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import indexHtml from "../../index.html?raw";
import bootSource from "../../public/theme-boot.js?raw";
import { startLanguage } from "../shared/i18n";
import { renderApp } from "../test/render";

const boot = () => new Function(bootSource)();
const root = document.documentElement;

afterEach(() => {
  localStorage.clear();
  root.lang = "";
  delete root.dataset.theme;
  vi.restoreAllMocks();
});

describe("the theme at startup", () => {
  it("loads the boot script before anything else in the head, as a classic script", () => {
    const head = new DOMParser().parseFromString(indexHtml, "text/html").head;
    const script = head.querySelector("script");
    expect(script?.getAttribute("src")).toBe("/theme-boot.js");
    expect(script?.hasAttribute("type") || script?.hasAttribute("defer") || script?.hasAttribute("async")).toBe(false);
    expect(head.querySelector('meta[name="color-scheme"]')?.getAttribute("content")).toBe("light dark");
  });

  it("applies the theme the person chose on the last run before the first paint", async () => {
    const user = userEvent.setup();
    const { unmount } = await renderApp();
    await user.click(screen.getByRole("button", { name: "Dark theme" }));
    unmount();
    delete root.dataset.theme;
    boot();
    expect(root.dataset.theme).toBe("dark");
  });

  it("leaves the operating system in charge when nothing valid is saved", () => {
    boot();
    expect(root.dataset.theme).toBeUndefined();
    localStorage.setItem("kotev.theme", "sepia");
    boot();
    expect(root.dataset.theme).toBeUndefined();
  });

  it("names the page's language before the first paint, by the same rule as the app", () => {
    for (const [saved, system] of [
      [null, "fr-CA"],
      [null, "de-DE"],
      ["en", "fr-FR"],
      ["fr", "en-GB"],
      ["tlh", "fr-FR"],
    ] as const) {
      vi.spyOn(navigator, "language", "get").mockReturnValue(system);
      if (saved === null) localStorage.removeItem("kotev.language");
      else localStorage.setItem("kotev.language", saved);
      boot();
      expect(root.lang).toBe(startLanguage());
    }
  });

  it("starts with the system theme when storage cannot be read", () => {
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new DOMException("storage is off", "SecurityError");
    });
    expect(boot).not.toThrow();
    expect(root.dataset.theme).toBeUndefined();
  });
});
