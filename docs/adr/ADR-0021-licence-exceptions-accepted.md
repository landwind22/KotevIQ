---
status: accepted
date: 2026-11-26
decision-makers: repository owner, delegated to the engineering lead
---

# Accept five licences outside the specification's allow-list, each for a named reason

## Context and Problem Statement

The specification allows MIT, Apache-2.0, BSD, ISC, Zlib and MPL-2.0.
[ADR-0002](ADR-0002-technology-stack-and-versions.md) widened the list by Unicode-3.0 and 0BSD
and added per-crate exceptions, and it left one fact unchecked: whether the SQLCipher build
links libtomcrypt, whose sources carry the WTFPL. The interface's dependency tree also brings
licences ADR-0002 did not cover. Which exceptions stand, and on what evidence?

## Considered Options

- Accept each exception with its reason recorded, and check the libtomcrypt question on the
  built library.
- Refuse them and replace the dependencies.

## Decision Outcome

Chosen option: accept each with its reason, because none of them places a duty on KotevIQ's
clients, and replacing SQLCipher, the URL parser or the router would cost more than it protects.

| Licence | Where it comes from | Why it is accepted |
|---|---|---|
| Unicode-3.0 | `idna` and the ICU4X crates, through `url`, which `reqwest` and `lettre` need; `unicode-ident` | A permissive licence for Unicode data. It has no copyleft term. |
| 0BSD | `quoted_printable` through `lettre`; `tslib` in the interface | Public-domain equivalent. |
| MIT-0 | `borrow-or-share` | MIT without the attribution clause. |
| Unlicense | `isbot`, a dependency of TanStack Router; `jiff` offers it beside MIT | Public-domain dedication. `isbot` is installed but is not in the built bundle. |
| BlueOak-1.0.0 | `graceful-fs` and `lru-cache`, in development tooling only | Permissive. Nothing under it ships. |
| blessing, WTFPL | `sqlcipher-src`, the vendored SQLCipher sources | SQLite's public-domain notice, and libtomcrypt's licence. See below. |

`sqlcipher-src` ships libtomcrypt's sources, but this build does not compile them in. The
crypto provider is OpenSSL. Checked on the built library on 2026-11-26:

	nm target/debug/build/libsqlite3-sys/*/out/libsqlcipher.a | grep -ciE 'ltc_|tomcrypt|register_cipher'

printed `0`, and the same listing contains `sqlcipher_openssl_setup`. The check was run on the
Linux build only.

`webpki-roots` (CDLA-Permissive-2.0) stays refused. The crates that make HTTPS calls use `ring`
and the operating system's certificate store.

## Consequences

- Good, because each exception is narrow and has a reason someone can re-check.
- Bad, because the allow-list in `deny.toml` covers the Cargo tree only. Nothing gates the
  interface's licences in CI yet.
- Bad, because the libtomcrypt check is manual and was run on one platform. A change of
  SQLCipher's crypto provider on Windows would not be noticed.
- Revisit when `rusqlite` or `sqlcipher-src` is upgraded, and when the Windows build first runs:
  repeat the check there.

## Confirmation

- `cargo deny --locked check licenses` passes with the exceptions in `deny.toml`.
- The command above, run after any SQLCipher upgrade.
