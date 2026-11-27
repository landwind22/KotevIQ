---
status: accepted
date: 2026-11-26
decision-makers: repository owner, delegated to the engineering lead
---

# Protect the database key and the device identity with the operating system's own APIs

## Context and Problem Statement

Each PC holds two long-lived secrets: the 32-byte key of its SQLCipher database and its device
identity (an Ed25519 signing key and an X25519 key). The specification says private keys never
sit in a plain file and names DPAPI or the TPM on Windows and the Keychain on macOS. The first
plan was the `keyring` crate. Its version 4.2 cannot be built without a Linux secret-service
backend whose dependency tree carries three unmaintained-crate advisories (RUSTSEC-2026-0370,
-0371 and -0372), and that fails the supply-chain gate even when the feature is off. The backend
was removed from `kotev-crypto`. How are the two secrets protected?

## Considered Options

- Call the operating system's data-protection API directly from the desktop shell: DPAPI on
  Windows through the `windows` crate, the Keychain on macOS through `security-framework`.
- Keep `keyring` and accept the three advisories with VEX statements.
- Derive the database key from the app passcode alone.
- Store the secrets in a file readable only by the user.

## Decision Outcome

Chosen option: call the operating system's API directly, because it adds no cross-platform
dependency tree, Windows is the first target, and the `windows` crate is already needed for
scheduled toasts.

- The shell defines one small port: store, load and delete a named secret.
- On Windows the implementation protects each secret with DPAPI in the current user's scope and
  keeps the protected blob in the app-data folder. Only that Windows user on that PC can
  unprotect it, which is the "bound to the device and the OS user" rule in the specification.
- On macOS the implementation uses the login Keychain.
- There is no Linux implementation. Tests use an in-memory store. A build with no secret store
  refuses to start: it never falls back to a plain file.
- Content keys for tenders stay in the encrypted database
  ([ADR-0013](ADR-0013-key-hierarchy-and-key-delivery.md)), so only the database key and the
  device identity need the operating system's protection.
- The app passcode (FR-74) locks the interface. It is not the source of the database key, so a
  forgotten passcode does not destroy the index.

## Consequences

- Good, because the advisory-carrying dependency tree is gone from the lockfile.
- Good, because the secrets are bound to the Windows user and the PC without any code of ours
  handling the wrapping key.
- Bad, because DPAPI in user scope does not stop other software running as the same user. Disk
  encryption (FR-101) and the app lock remain necessary.
- Bad, because the two implementations cannot be compiled or run on the Linux machines this
  repository is developed on. They are verified only on Windows and macOS runners.
- Revisit when a client asks for hardware binding: the TPM with Windows Hello is the next step.

## Confirmation

- None yet. The port and both implementations belong to the desktop shell, which is the next
  step. Until they exist, the desktop app cannot start outside tests.
- `Cargo.lock` contains no `keyring`, `zbus` or `zvariant` entry.
