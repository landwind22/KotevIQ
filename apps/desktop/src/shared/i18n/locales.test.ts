import { describe, expect, it } from "vitest";
import { locales } from ".";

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
});
