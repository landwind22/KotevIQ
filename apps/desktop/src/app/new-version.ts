const RELOADED_AT = "koteviq.reloaded-at";
const ONE_MINUTE = 60_000;

/**
 * After an update the server holds no file of the version that this tab still runs, so a screen that was not open yet
 * cannot load. A reload brings the new version and opens that screen. One a minute at most: when the reload did not
 * help, the error screen has to stay readable.
 */
export function reloadForANewVersion(reload: () => void = () => window.location.reload()) {
  window.addEventListener("vite:preloadError", () => {
    if (!navigator.onLine) return;
    try {
      if (Date.now() - Number(sessionStorage.getItem(RELOADED_AT)) < ONE_MINUTE) return;
      sessionStorage.setItem(RELOADED_AT, String(Date.now()));
    } catch {
      return;
    }
    reload();
  });
}
