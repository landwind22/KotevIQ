/** What was typed as a single line. The window takes no line break in a short text, and a reason needs none. */
export const asOneLine = (typed: string): string => typed.trim().replace(/\s+/g, " ");
