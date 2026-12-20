import { describe, expect, it } from "vitest";
import css from "./theme.css?raw";

function resolveThemeTokens(): { light: Record<string, string>; dark: Record<string, string> } {
  const rootStart = css.indexOf(":root {");
  if (rootStart < 0) throw new Error("no :root block in theme.css");
  const rootBody = css.slice(rootStart, css.indexOf("}", rootStart));

  const primitives = Object.fromEntries(
    [...rootBody.matchAll(/--(p-[\w-]+):\s*(#[0-9a-f]{6});/g)].map((m) => [m[1], m[2]]),
  );

  const light: Record<string, string> = {};
  const dark: Record<string, string> = {};
  for (const m of rootBody.matchAll(/--([\w-]+):\s*light-dark\(var\(--(p-[\w-]+)\),\s*var\(--(p-[\w-]+)\)\);/g)) {
    const [, name, lightRef, darkRef] = m;
    if (!name || !lightRef || !darkRef) continue;
    light[name] = primitives[lightRef] ?? "";
    dark[name] = primitives[darkRef] ?? "";
  }
  return { light, dark };
}

function luminance(hex: string): number {
  const [r = 0, g = 0, b = 0] = [1, 3, 5].map((i) => {
    const c = Number.parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function ratio(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return ((hi ?? 0) + 0.05) / ((lo ?? 0) + 0.05);
}

const TEXT: [string, string][] = [
  ["ink", "paper"],
  ["ink", "sheet"],
  ["ink-2", "paper"],
  ["ink-2", "sheet"],
  ["sheet", "ink"],
  ["sheet", "focus"],
  ["go", "go-wash"],
  ["go", "sheet"],
  ["go", "paper"],
  ["mid", "mid-wash"],
  ["mid", "sheet"],
  ["mid", "paper"],
  ["nogo", "nogo-wash"],
  ["nogo", "sheet"],
  ["nogo", "paper"],
  ["ink", "nogo-wash"],
  ["ink-2", "nogo-wash"],
  ["go", "nogo-wash"],
  ["mid", "nogo-wash"],
  ["ink", "mid-wash"],
  ["ink-2", "mid-wash"],
  ["ink", "go-wash"],
  ["ink-2", "go-wash"],
  ["ink", "ext-wash"],
  ["ink-2", "ext-wash"],
  ["ext", "ext-wash"],
  ["ext", "sheet"],
];

const NON_TEXT: [string, string][] = [
  ["focus", "sheet"],
  ["focus", "paper"],
  ["focus", "nogo-wash"],
  ["focus", "mid-wash"],
  ["focus", "go-wash"],
  ["rule-strong", "sheet"],
  ["rule-strong", "paper"],
  ["go", "paper"],
  ["mid", "paper"],
  ["nogo", "paper"],
];

describe("WCAG 2.2 AA contrast of the three-layer theme tokens", () => {
  const themes = resolveThemeTokens();

  it("defines both light and dark semantic palettes from a single light-dark() source", () => {
    expect(Object.keys(themes.light).length).toBeGreaterThanOrEqual(15);
    expect(Object.keys(themes.dark)).toEqual(Object.keys(themes.light));
    expect(css).toContain("--font-mono:");
    expect(css).toContain("slashed-zero");
  });

  for (const [name, tokens] of Object.entries(themes)) {
    it(`${name}: text reaches 4.5:1 and interactive/focus boundaries reach 3:1`, () => {
      const fails = [
        ...TEXT.map(([f, b]) => [f, b, 4.5] as const),
        ...NON_TEXT.map(([f, b]) => [f, b, 3] as const),
      ].flatMap(([f, b, min]) => {
        const value = ratio(tokens[f] ?? "", tokens[b] ?? "");
        return value >= min ? [] : [`${f} on ${b}: ${value.toFixed(2)} < ${min}`];
      });
      expect(fails).toEqual([]);
    });
  }
});
