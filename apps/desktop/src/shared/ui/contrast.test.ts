import { describe, expect, it } from "vitest";
import css from "./theme.css?raw";

function block(selector: string): Record<string, string> {
  const start = css.indexOf(`${selector} {`);
  if (start < 0) throw new Error(`no block for ${selector}`);
  const body = css.slice(start, css.indexOf("}", start));
  return Object.fromEntries([...body.matchAll(/--([\w-]+):\s*(#[0-9a-f]{6});/g)].map((m) => [m[1], m[2]]));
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

// [foreground, background] pairs the components actually draw.
const TEXT: [string, string][] = [
  ["ink", "paper"],
  ["ink", "sheet"],
  ["ink-2", "paper"],
  ["ink-2", "sheet"],
  ["sheet", "ink"],
  ["go", "go-wash"],
  ["go", "sheet"],
  ["mid", "mid-wash"],
  ["mid", "sheet"],
  ["nogo", "nogo-wash"],
  ["nogo", "sheet"],
  ["nogo", "paper"],
  ["ink", "nogo-wash"],
  ["ink-2", "nogo-wash"],
  ["go", "nogo-wash"],
  ["mid", "nogo-wash"],
  ["go", "paper"],
  ["mid", "paper"],
  ["ink", "mid-wash"],
  ["ink-2", "mid-wash"],
  ["ink", "go-wash"],
  ["ink", "ext-wash"],
  ["ext", "ext-wash"],
  ["ext", "sheet"],
];
// Focus rings, control borders and bar fills: WCAG 1.4.11 asks 3:1.
const NON_TEXT: [string, string][] = [
  ["focus", "sheet"],
  ["focus", "paper"],
  ["rule-strong", "sheet"],
  ["go", "paper"],
  ["mid", "paper"],
  ["nogo", "paper"],
];

describe("WCAG 2.2 AA contrast of the theme tokens", () => {
  const themes = { light: block(":root"), dark: block(':root[data-theme="dark"]') };

  it("the system dark theme and the chosen dark theme are the same tokens", () => {
    expect(block(':root:not([data-theme="light"])')).toEqual(themes.dark);
  });

  for (const [name, tokens] of Object.entries(themes)) {
    it(`${name}: text reaches 4.5:1 and controls reach 3:1`, () => {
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
