import { describe, expect, it } from "vitest";
import css from "./theme.css?raw";

const components = Object.entries(
  import.meta.glob<string>(["/src/**/*.tsx", "!/src/**/*.test.tsx"], { query: "?raw", import: "default", eager: true }),
);

describe("motion respects prefers-reduced-motion", () => {
  it("every animation or transition class is gated on motion-safe", () => {
    const ungated = components.flatMap(([file, text]) =>
      [...text.matchAll(/(?<![\w:-])(?:[\w-]+:)*(animate-[\w-]+|transition(?:-[\w-]+)?)\b/g)]
        .filter((m) => !m[0].includes("motion-safe:"))
        .map((m) => `${file}: ${m[0]}`),
    );
    expect(ungated).toEqual([]);
  });

  it("zeroes motion duration tokens cleanly under prefers-reduced-motion without !important", () => {
    expect(css).toMatch(/@media \(prefers-reduced-motion: reduce\)[\s\S]*--motion-fast:\s*0ms/);
    expect(css).toMatch(/@media \(prefers-reduced-motion: reduce\)[\s\S]*--motion-normal:\s*0ms/);
    expect(css).not.toContain("!important");
  });
});
