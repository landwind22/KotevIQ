import { describe, expect, it } from "vitest";
import { APPROVED_PRIVACY_WORDING } from "./privacy";

// Every file the interface ships or tests, read as text. This file is left out: it holds the patterns.
const sources = Object.entries(
  import.meta.glob<string>(["/src/**/*.{ts,tsx,json,css}", "/index.html", "!/src/shared/privacy.test.ts"], {
    query: "?raw",
    import: "default",
    eager: true,
  }),
);

// The claims the plan retired (spec 4.3), with close variants in English and French.
const RETIRED = [
  /zero[\s-]*(file[\s-]*)?transfers?/i,
  /no\s+files?\s+(is\s+|are\s+)?(ever\s+)?transferred/i,
  /keeps?\s+no\s+cop(y|ies)/i,
  /(never|does\s+not|doesn't|do\s+not|don't)\s+keeps?\s+(a\s+|any\s+)?cop(y|ies)/i,
  /no\s+cop(y|ies)\s+(is\s+|are\s+)?(ever\s+)?(kept|retained|stored)/i,
  /z[ée]ro\s+transferts?/i,
  /aucun\s+transfert/i,
  /(garde|conserve)\s+aucune\s+copie/i,
  /aucune\s+copie\s+(n'est\s+)?(conserv|gard)/i,
];

describe("honest claims", () => {
  it("the privacy wording is the plan's approved sentence, word for word", () => {
    expect(APPROVED_PRIVACY_WORDING).toBe(
      "Your files and search index never leave your PC. Only what you choose to publish goes to your organisation's Work Pack, encrypted so that KotevIQ cannot read it.",
    );
  });

  it("scans the whole interface", () => {
    const files = sources.map(([file]) => file);
    expect(files).toContain("/src/shared/i18n/en.json");
    expect(files).toContain("/src/shared/i18n/fr.json");
    expect(files).toContain("/src/app/Shell.tsx");
  });

  it("no locale file or component uses a retired claim", () => {
    const hits = sources.flatMap(([file, text]) =>
      RETIRED.filter((pattern) => pattern.test(text)).map((pattern) => `${file}: ${pattern}`),
    );
    expect(hits).toEqual([]);
  });

  it("the privacy claim lives in one constant and nowhere else", () => {
    const claims = sources.filter(([, text]) => /never\s+leave|ne\s+quittent\s+jamais|cannot\s+read\s+it/i.test(text));
    expect(claims.map(([file]) => file)).toEqual(["/src/shared/privacy.ts"]);
  });
});
