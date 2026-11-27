// The transport inside the desktop shell: each command goes over Tauri's IPC to the Rust core,
// which checks it against the window's capability. tauri-specta's generated commands file
// takes the place of this one and of the command names in api.ts; the reply schemas stay.
import { invoke } from "@tauri-apps/api/core";
import type { Transport } from "./api";

export const tauriTransport: Transport = (command, args) => invoke(command, args);
