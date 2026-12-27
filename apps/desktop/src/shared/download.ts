/** Hands a file to the person through the browser's own download. */
export function download(filename: string, type: string, content: string | number[] | Uint8Array<ArrayBuffer>) {
  const url = URL.createObjectURL(new Blob([Array.isArray(content) ? new Uint8Array(content) : content], { type }));
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  link.click();
  URL.revokeObjectURL(url);
}
