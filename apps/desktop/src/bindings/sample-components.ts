/** The most characters that a component may hold with all its names. */
const MOST_CHARS = 300;

/** Words from Greek and Latin: "analyses" is the plural of "analysis", and "appendices" that of "appendix". */
const OLD_ENDINGS = [
  [/sis$/u, "se"],
  [/dix$/u, "dice"],
  [/trix$/u, "trice"],
  [/ndex$/u, "ndice"],
] as const;

/** One form for the singular and the plural of an English or a French word. Both sides of a comparison go through it. */
const singular = (word: string): string =>
  OLD_ENDINGS.reduce((one, [ending, many]) => one.replace(ending, many), withoutPlural(word));

function withoutPlural(word: string): string {
  const one = /^.+[^s]s$/u.test(word) && !word.endsWith("sis") ? word.slice(0, -1) : word;
  if (/..aux$/u.test(one)) return /eaux$/u.test(one) ? one.slice(0, -1) : `${one.slice(0, -3)}al`;
  if (/..ie$/u.test(one)) return `${one.slice(0, -2)}y`;
  return /(x|ch|sh|ss)e$/u.test(one) ? one.slice(0, -1) : one;
}

/** Small words that count neither in a component nor in a clause. */
const SMALL_WORDS = new Set(["of", "the", "de", "du", "des", "la", "le", "les"]);

/** Letters that Unicode does not take apart, as the core reads them. */
const LETTERS: Record<string, string> = {
  ø: "o",
  đ: "d",
  ð: "d",
  ħ: "h",
  ı: "i",
  ł: "l",
  ŧ: "t",
  æ: "ae",
  œ: "oe",
  ß: "ss",
};

/** The words of a text as the core compares them. "ISO9001" holds the same two as "ISO 9001". */
function compared(text: string): string[] {
  const plain = text
    .replace(/[™℠]/gu, " ")
    .normalize("NFKD")
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .replace(/[øđðħıłŧæœß]/gu, (letter) => LETTERS[letter] ?? letter)
    .replace(/[\u2018\u2019\u02bc]/gu, "'")
    // The "l" of "l'offre" and the "s" of "the bidder's".
    .replace(/(?<![\p{L}\p{N}])(?:[cdjlmnst]|qu)'(?=[\p{L}\p{N}])/gu, " ")
    .replace(/(?<=[\p{L}\p{N}])'s(?![\p{L}\p{N}])/gu, " ");
  return (plain.match(/[\p{L}\p{N}]+/gu) ?? [])
    .filter((word) => !SMALL_WORDS.has(word))
    .flatMap((word) =>
      word === "and" || word === "et" ? ["and"] : (word.match(/\p{N}+|\P{N}+/gu) ?? []).map(singular),
    );
}

/** The parts that punctuation keeps apart. "No. 5" stays whole. */
const phrasesOf = (text: string): string[][] =>
  text.split(/(?<!(?<![\p{L}\p{N}])no(?=\.\s*\d))[.,;:!?](?=\s|$)/iu).map(compared);

/** The mark before an entry of a list: "1.", "(a)", "iv)", "1-" or a bullet. */
const LIST_MARKS = /^(?:(?:[-–—*•·▪o]|\(?(?:[\d.]{1,6}|[a-z]|[ivx]{1,4})[.):–-])(?:\s+|$))+/iu;

/** What the Authority entered on one line: a name, then other words for the same thing after semicolons. */
const parts = (entered: string): string[] =>
  entered
    .split(";")
    .map((part) => part.trim().replace(LIST_MARKS, "").replace(/\s+/gu, " "))
    .filter(Boolean);

/** A name that a mark takes apart stands for other words than one without it, because it is compared in another way. */
const crossesPhrases = (name: string): boolean => phrasesOf(name).filter((words) => words.length > 0).length > 1;
const keyOf = (name: string): string => `${compared(name).join(" ")}${crossesPhrases(name) ? "," : ""}`;

export const componentName = (entered: string): string => parts(entered)[0] ?? "";

function isUsable(entered: string): boolean {
  const names = parts(entered);
  const saysSomething = (name: string) => compared(name).some((word) => word !== "and" && /\p{L}.*\p{L}/u.test(word));
  return names.length > 0 && names.every(saysSomething);
}

/** The list as the core keeps it, or null when it refuses a line. Lines that share a name become one component. */
export function readComponents(entered: string[]): string[] | null {
  let kept: string[][] = [];
  for (const line of entered.filter((one) => one.trim() !== "")) {
    if (!isUsable(line)) return null;
    const keys = new Set(parts(line).map(keyOf));
    const same = kept.filter((names) => names.some((name) => keys.has(keyOf(name))));
    const names = [...same.flat(), ...parts(line)];
    const joined = names.filter((name, at) => names.findIndex((other) => keyOf(other) === keyOf(name)) === at);
    const [first] = same;
    kept = first
      ? kept.filter((one) => one === first || !same.includes(one)).map((one) => (one === first ? joined : one))
      : [...kept, joined];
  }
  const list = kept.map((names) => names.join("; "));
  return list.length <= 100 && list.every((line) => line.length <= MOST_CHARS) ? list : null;
}

/** Whether a clause names a component: all its words stand in one phrase, with at most one other word between them. */
export function names(clause: string, entered: string): boolean {
  const phrases = phrasesOf(clause);
  return parts(entered).some((name) => {
    const key = compared(name);
    const count = (among: string[], word: string) => among.filter((other) => other === word).length;
    return (crossesPhrases(name) ? [phrases.flat()] : phrases).some((words) =>
      words.some((_, start) => {
        const together = words.slice(start, start + key.length + 1);
        return key.every((word) => word === "and" || count(together, word) >= count(key, word));
      }),
    );
  });
}
