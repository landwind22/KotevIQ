import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./app/App";
import { createApi } from "./bindings/api";
import { createCoreRuntime } from "./bindings/core";
import "./shared/ui/theme.css";

const runtime = createCoreRuntime();
const api = createApi(runtime.transport);

const root = document.getElementById("root");
if (root === null) throw new Error("index.html has no #root element");
createRoot(root).render(
  <StrictMode>
    <App api={api} clock={runtime.clock} sample={runtime.sample} />
  </StrictMode>,
);
