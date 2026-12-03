// Stand-in for the command bindings tauri-specta generates from the Rust commands in
// apps/desktop/src-tauri. The generated file replaces this module and is never edited by hand.
// It is the only place allowed to reach the core: a lint rule bans importing @tauri-apps/api
// or calling invoke( anywhere else. Every reply is parsed before the interface sees it.
import type { z } from "zod";
import {
  AuthorityDesk,
  type CodeSymbols,
  CommandError,
  type DocId,
  type ErrorCode,
  type PageNo,
  SectionWorkspace,
  Session,
  SyncStatus,
  type TenderId,
  ThisPc,
} from "./schema";

/** Sends one named command to the core and resolves with its raw JSON reply. */
export type Transport = (command: string, args?: Record<string, unknown>) => Promise<unknown>;

export interface Api {
  session(): Promise<Session>;
  syncStatus(): Promise<SyncStatus>;
  authorityDesk(args: { tenderId: TenderId }): Promise<AuthorityDesk>;
  /** The section the signed-in key owns. The core decides which, so a lead cannot ask for another. */
  mySection(args: { tenderId: TenderId }): Promise<SectionWorkspace>;
  /** Opens a tender document at a page in the core's viewer. The interface never sees the file. */
  openSource(args: { docId: DocId; page: PageNo }): Promise<void>;
  thisPc(): Promise<ThisPc>;
  pinAuthority(args: { directory: ArrayBuffer; fingerprintCode: CodeSymbols }): Promise<void>;
}

export class ContractError extends Error {
  constructor(
    readonly command: string,
    readonly issues: readonly z.core.$ZodIssue[],
  ) {
    super(`The reply to ${command} did not match the contract`);
  }
}

export class CoreRefusal extends Error {
  constructor(
    readonly command: string,
    readonly code: ErrorCode,
  ) {
    super(`The core refused ${command}: ${code}`);
  }
}

async function call<S extends z.ZodType>(
  transport: Transport,
  schema: S,
  command: string,
  args?: Record<string, unknown>,
): Promise<z.infer<S>> {
  const parsed = schema.safeParse(await transport(command, args));
  if (!parsed.success) throw new ContractError(command, parsed.error.issues);
  return parsed.data;
}

export function createApi(raw: Transport): Api {
  const transport: Transport = (command, args) =>
    raw(command, args).catch((error: unknown) => {
      const refusal = CommandError.safeParse(error);
      throw refusal.success ? new CoreRefusal(command, refusal.data.code) : error;
    });
  return {
    session: () => call(transport, Session, "session"),
    syncStatus: () => call(transport, SyncStatus, "sync_status"),
    authorityDesk: (args) => call(transport, AuthorityDesk, "authority_desk", args),
    mySection: (args) => call(transport, SectionWorkspace, "my_section", args),
    openSource: async (args) => {
      await transport("open_source", args);
    },
    thisPc: () => call(transport, ThisPc, "this_pc"),
    pinAuthority: async ({ directory, fingerprintCode }) => {
      await transport("pin_authority", { directory: Array.from(new Uint8Array(directory)), fingerprintCode });
    },
  };
}
