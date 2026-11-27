// Which core the interface talks to, chosen when the bundle is built: `vite build --mode shell`
// reaches the Rust core, while tests and `pnpm dev` keep the in-memory one. Vite replaces
// import.meta.env.MODE with a literal, so the shell bundle carries no sample data.
import type { Transport } from "./api";
import { memoryCore, sampleWorld } from "./memory";
import { tauriTransport } from "./tauri";

export function coreTransport(): Transport {
  return import.meta.env.MODE === "shell" ? tauriTransport : memoryCore(sampleWorld()).transport;
}
