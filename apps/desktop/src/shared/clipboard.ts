/** Copies text, and rejects where the page has no clipboard, so that every caller can say it failed. */
export async function copyText(text: string): Promise<void> {
  if (!navigator.clipboard) throw new Error("no clipboard");
  await navigator.clipboard.writeText(text);
}
