import { describe, expect, it } from "vitest";
import design from "../../../DESIGN.md?raw";
import indexHtml from "../../../index.html?raw";
import manifest from "../../../public/manifest.webmanifest?raw";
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

  it("gives every colour that carries meaning a system colour in a Windows contrast theme", () => {
    const block = css.slice(css.indexOf("@media (forced-colors: active)"));
    const remapped = [...block.slice(0, block.indexOf("}")).matchAll(/--([\w-]+):/g)].map((m) => m[1]);
    expect(remapped.sort()).toEqual(Object.keys(themes.light).sort());
  });

  it("keeps the label of an ink-filled control readable there, where the browser lays a plate behind text", () => {
    const sources = import.meta.glob<string>("/src/**/*.tsx", { query: "?raw", import: "default", eager: true });
    const inverted = Object.entries(sources).flatMap(([file, source]) =>
      [...source.matchAll(/className="([^"]*text-sheet[^"]*)"/g)].map((m) => ({ file, classes: m[1] ?? "" })),
    );
    expect(inverted.length).toBeGreaterThan(0);
    expect(inverted.filter(({ classes }) => !classes.includes("forced-color-adjust-none"))).toEqual([]);
  });

  it("raises every rule and the second text tone to at least 4.5:1 when more contrast is asked for", () => {
    const block = css.slice(css.indexOf("@media (prefers-contrast: more)"));
    const swaps = [...block.slice(0, block.indexOf("}")).matchAll(/--([\w-]+):\s*var\(--([\w-]+)\);/g)];
    expect(swaps.map((m) => m[1]).sort()).toEqual(["ink-2", "rule", "rule-strong"]);
    for (const tokens of Object.values(themes)) {
      const strong: Record<string, string> = { ...tokens, "rule-strong": tokens.ink ?? "", "ink-2": tokens.ink ?? "" };
      strong.rule = strong["rule-strong"] ?? "";
      for (const name of ["ink-2", "rule", "rule-strong"])
        for (const ground of ["sheet", "paper"])
          expect(ratio(strong[name] ?? "", strong[ground] ?? "")).toBeGreaterThanOrEqual(4.5);
    }
  });

  it("paints the window frame, the install splash and DESIGN.md with the same colours as the app", () => {
    const head = new DOMParser().parseFromString(indexHtml, "text/html").head;
    const frame = (scheme: string) =>
      head
        .querySelector(`meta[name="theme-color"][media="(prefers-color-scheme: ${scheme})"]`)
        ?.getAttribute("content");
    expect(frame("light")).toBe(themes.light.sheet);
    expect(frame("dark")).toBe(themes.dark.sheet);
    expect(JSON.parse(manifest)).toMatchObject({
      background_color: themes.light.paper,
      theme_color: themes.light.sheet,
    });
    const documented = new Set([...design.matchAll(/^ {2}[\w-]+: "(#[0-9a-f]{6})"$/gm)].map((m) => m[1]));
    const shipped = new Set([...Object.values(themes.light), ...Object.values(themes.dark)]);
    expect([...documented].sort()).toEqual([...shipped].sort());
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
