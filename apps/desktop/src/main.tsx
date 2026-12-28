import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./app/App";
import { reloadForANewVersion } from "./app/new-version";
import { createApi } from "./bindings/api";
import { createCoreRuntime } from "./bindings/core";
import { startLanguage } from "./shared/i18n";
import "./shared/ui/theme.css";

const runtime = createCoreRuntime();
const api = createApi(runtime.transport);

if (import.meta.env.MODE !== "shell" && "serviceWorker" in navigator) {
  window.addEventListener("load", () => {
    void navigator.serviceWorker.register("/sw.js").catch((err: unknown) => {
      console.warn("Service worker registration skipped:", err);
    });
  });
}

// The installed app carries all its files with it.
if (import.meta.env.MODE !== "shell") reloadForANewVersion();

const root = document.getElementById("root");
if (root === null) throw new Error("index.html has no #root element");
createRoot(root).render(
  <StrictMode>
    <App api={api} language={startLanguage()} clock={runtime.clock} sample={runtime.sample} />
  </StrictMode>,
);
