import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./app/App";
import { createApi } from "./bindings/api";
import { coreTransport } from "./bindings/core";
import "./shared/ui/theme.css";

const api = createApi(coreTransport());

const root = document.getElementById("root");
if (root === null) throw new Error("index.html has no #root element");
createRoot(root).render(
  <StrictMode>
    <App api={api} />
  </StrictMode>,
);
