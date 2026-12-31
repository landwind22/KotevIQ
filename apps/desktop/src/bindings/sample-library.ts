/** The Reference Library and the layout check of the sample core. The words of its sources are made up. */
import type { z } from "zod";
import type { HeritageSearch, InstalledLibrary, LayoutCheck, LibraryNotice } from "./schema";

type Source = z.input<typeof InstalledLibrary>["sources"][number];
/** What a library holds: each source with its text. */
export type WireLibrary = { version: number; sources: (Source & { text: string })[] };

const RIGHTS = { licence: "CC-BY-4.0", redistribution: "allowed with attribution" };
export const SAMPLE_LIBRARY: WireLibrary = {
  version: 3,
  sources: [
    {
      name: "Local Content Act (sample)",
      ...RIGHTS,
      jurisdiction: "Nigeria",
      effective_date: "2010-04-22",
      text: "The bidder shall submit the Form of Declaration with its plan for local content.",
    },
    {
      name: "Guide to safety plans (sample)",
      ...RIGHTS,
      jurisdiction: null,
      effective_date: null,
      text: "A safety plan names who stops the work, and an audit to ISO 45001 looks at how often they did.",
    },
    {
      name: "Public Tenders Regulation (sample)",
      ...RIGHTS,
      jurisdiction: "Ghana",
      effective_date: "2024-01-01",
      text: "A tenderer shall submit the Form of Bid Security in a separate envelope.",
    },
  ],
};

export function libraryReply(
  library: WireLibrary | undefined,
  notice: LibraryNotice | null = null,
): z.input<typeof InstalledLibrary> {
  const { version, sources } = library ?? { version: 0, sources: [] };
  const newer_available = notice && notice.version > version ? notice : null;
  return { version, sources: sources.map(({ text: _, ...source }) => source), newer_available };
}

export function libraryPassages(
  library: WireLibrary | undefined,
  terms: readonly string[],
): z.input<typeof HeritageSearch>["library"] {
  return (library?.sources ?? [])
    .filter(({ name, text }) => terms.some((term) => `${name} ${text}`.toLowerCase().includes(term)))
    .map(({ text, ...source }) => ({ source, excerpt: text }));
}

/** The drafts of the sample tender are two pages, and that of Finance is a file that the app cannot read. */
export function layoutReply(
  library: WireLibrary | undefined,
  jurisdiction: string | null,
  hasEveryFile: boolean,
): z.input<typeof LayoutCheck> {
  const inTender = { place: "tender" as const, document: "ITT.pdf", page: 6 };
  const here = jurisdiction?.trim().toLowerCase();
  const others = new Set<string>();
  const rules: z.input<typeof LayoutCheck>["rules"] = [
    {
      asks: { rule: "page_limit", at_most: 1 },
      found_in: inTender,
      quote: "The bid shall not exceed 1 page.",
      is_broken: true,
    },
    {
      asks: { rule: "file_naming" },
      found_in: inTender,
      quote: "Name each file as Lot_Bidder_Part.pdf.",
      is_broken: false,
    },
  ];
  for (const { name, text, jurisdiction: place } of library?.sources ?? []) {
    const form = /Form of [A-Z]\w+( [A-Z]\w+)*/.exec(text)?.[0];
    if (place !== null && place.toLowerCase() !== here) others.add(place);
    else if (form) {
      const found_in = { place: "library" as const, source: name };
      rules.push({ asks: { rule: "required_form", name: form }, found_in, quote: text, is_broken: false });
    }
  }
  return {
    rules,
    broken: 1,
    left_out: 0,
    pages: 2,
    unread: ["finance"],
    has_every_file: hasEveryFile,
    jurisdiction,
    other_jurisdictions: [...others].sort(),
  };
}
