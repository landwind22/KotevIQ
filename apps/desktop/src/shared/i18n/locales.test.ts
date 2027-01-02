import { describe, expect, it } from "vitest";
import { createI18n, locales } from ".";

type Tree = { [key: string]: string | Tree };

function flatten(tree: Tree, prefix = ""): Map<string, string> {
  const out = new Map<string, string>();
  for (const [key, value] of Object.entries(tree)) {
    const path = prefix ? `${prefix}.${key}` : key;
    if (typeof value === "string") out.set(path, value);
    else for (const [k, v] of flatten(value, path)) out.set(k, v);
  }
  return out;
}

const placeholders = (text: string) => [...text.matchAll(/\{\{(\w+)\}\}/g)].map((m) => m[1]).sort();

describe("locales", () => {
  const en = flatten(locales.en);
  const fr = flatten(locales.fr);

  it("every key exists in both English and French", () => {
    expect([...fr.keys()].filter((k) => !en.has(k))).toEqual([]);
    expect([...en.keys()].filter((k) => !fr.has(k))).toEqual([]);
  });

  it("no string is empty and both languages fill the same placeholders", () => {
    for (const [key, text] of en) {
      expect(text.trim(), key).not.toBe("");
      expect(fr.get(key)?.trim(), key).not.toBe("");
      expect(placeholders(fr.get(key) ?? ""), key).toEqual(placeholders(text));
    }
  });

  it("keeps French orthotypography and avoids uncontracted interpolation templates", () => {
    for (const [key, text] of fr) {
      const withoutEnglishTitle =
        key === "enrol.problem.already_pinned" ? text.replace("How to replace the Authority's PC", "") : text;
      expect(withoutEnglishTitle, key).not.toContain("'");
      expect(text, key).not.toContain("\u00ba");
      const cleaned = text.replace(/https?:\/\/\S*|ISO\s+\d+:\d+/g, "");
      expect(cleaned, key).not.toMatch(/[ \u202f][;:?!%]/);
      expect(cleaned, key).not.toMatch(/[^\s\u00a0][;:?!%]/);
      expect(text, key).not.toMatch(/«(?!\u00a0)/);
      expect(text, key).not.toMatch(/(?<!\u00a0)»/);
      expect(text, key).not.toMatch(/(?:\d|\}\}) (?:h|j|s|min|Go|Mo|Mio|o|tok\/s)(?![\p{L}’'])/u);
      expect(text, key).not.toMatch(/\b(?:p\.|n°) (?:\d|\{\{)/);
      expect(text, key).not.toContain("de le {{");
      expect(text, key).not.toContain("heure de {{city}}");
      expect(text, key).not.toContain("à {{city}}");
    }
  });

  it("pluralizes readability counts independently and handles zero in French", () => {
    const i18n = createI18n("fr");
    const summary = (scanned: number, unreadable: number) =>
      i18n.t("sourceViewer.readabilitySummary", {
        scanned: i18n.t("sourceViewer.readabilityScanned", { count: scanned, n: String(scanned) }),
        unreadable: i18n.t("sourceViewer.readabilityUnreadable", { count: unreadable, n: String(unreadable) }),
      });

    expect(summary(10, 0)).toBe("10 pages analysées, 0 illisible");
    expect(summary(10, 1)).toBe("10 pages analysées, 1 illisible");
    expect(summary(10, 2)).toBe("10 pages analysées, 2 illisibles");
    expect(summary(1, 0)).toBe("1 page analysée, 0 illisible");
    expect(i18n.t("learning.quality.tooFewNone")).toBe(
      "Aucune autre offre n’a encore été diffusée. L’analyse commence à la deuxième.",
    );
    expect(i18n.t("learning.quality.tooFewOne", { n: "1" })).toBe(
      "1 autre offre a été diffusée. L’analyse commence à la deuxième.",
    );
  });
});
