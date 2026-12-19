// Which core the interface talks to, chosen when the bundle is built: `vite build --mode shell`
// reaches the Rust core, while tests and `pnpm dev` keep the in-memory one. Vite replaces
// import.meta.env.MODE with a literal, so the shell bundle carries no sample data.
import type { Transport } from "./api";
import { memoryCore, SAMPLE_NOW, sampleWorld } from "./memory";
import { createSampleController, type SampleController } from "./sample-scenarios";
import { tauriTransport } from "./tauri";

export interface CoreRuntime {
  transport: Transport;
  clock: () => number;
  sample: SampleController | null;
}

export function coreTransport(): Transport {
  return import.meta.env.MODE === "shell" ? tauriTransport : memoryCore(sampleWorld()).transport;
}

export function coreClock(): () => number {
  if (import.meta.env.MODE === "shell") return Date.now;
  const offset = SAMPLE_NOW - Date.now();
  return () => Date.now() + offset;
}

export function createCoreRuntime(): CoreRuntime {
  if (import.meta.env.MODE === "shell") {
    return { transport: tauriTransport, clock: Date.now, sample: null };
  }
  const sample = createSampleController();
  return { transport: sample.transport, clock: sample.clock, sample };
}
