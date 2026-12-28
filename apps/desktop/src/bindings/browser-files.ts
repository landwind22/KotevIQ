// The file selection of the browser version. The installed app opens the system's dialog from the Rust core instead.
// The files are read in the page and go nowhere.

/** The types that the installed app offers in its dialog, too. */
const TENDER_FILES = ".pdf,.docx,.doc,.xlsx,.xls,.pptx,.ppt,.zip,.txt,.text,.md,.markdown";

/** Asks for one or more files. Answers none when the user cancels. */
export function chooseBrowserFiles(): Promise<File[]> {
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = true;
    input.accept = TENDER_FILES;
    input.hidden = true;
    const answer = () => {
      input.remove();
      resolve([...(input.files ?? [])]);
    };
    input.addEventListener("change", answer);
    input.addEventListener("cancel", answer);
    // Safari sends no event to an input that is not in the page.
    document.body.append(input);
    input.click();
  });
}
