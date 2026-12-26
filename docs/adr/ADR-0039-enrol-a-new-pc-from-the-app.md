---
status: accepted
date: 2026-11-28
decision-makers: engineering lead (an AI agent), at the repository owner's request to close the open issues with current industry standards. The owner has not reviewed this record.
---

# Enrol a new PC from the app: show its keys, then pin the Authority's key by a code read aloud

## Context and Problem Statement

[ADR-0015](ADR-0015-enrol-a-pc-by-fingerprint.md) decided how a PC comes to trust the
Authority's key: the key holder imports the signed directory and types the code of the
Authority's key, which the Authority reads aloud. The operations exist and are tested, but no
screen calls them, and `docs/runbooks/enrol-a-pc.md` marks each step "not available in the app
yet". Since the app runs on Linux ([ADR-0036](ADR-0036-run-the-desktop-app-on-linux-with-the-secret-service.md)),
a new PC opens on "This screen could not load", because every command it calls replies
`not_enrolled`. How does a new PC enrol from the app, without widening what the web view may
send to the core ([ADR-0023](ADR-0023-desktop-composition-root-is-plain-rust-with-tauri-behind-a-feature.md))?

## Considered Options

How the signed directory's bytes cross from the web view to the core:

- A JSON array of byte values in the ordinary arguments object.
- A base64 string in the arguments object.
- Tauri's raw request body (`tauri::ipc::Request`), with the code in a request header.

How each refusal reaches the screen:

- One error code per refusal the runbook names, in the existing `CommandError`.
- A reply type for the pin command with an outcome per refusal.
- The existing generic codes, with the screen guessing from the kind.

Where the screen lives:

- A route of its own outside the shell, which the shell sends a PC to when the session replies
  `not_enrolled`.
- The error screen, showing the enrolment form when the error is `not_enrolled`.

## Decision Outcome

Chosen options: a JSON array of bytes, one error code per refusal, and a route of its own.

**Two commands** (`apps/desktop/src-tauri/src/enrolment.rs`, wrapped in `src/shell.rs`):

- `this_pc` returns `public_keys`, this PC's `DevicePublic` as JSON, which is the exact form a
  directory entry takes, and `fingerprint_code`, the code of this PC's ID and both its keys (of the
  signing key alone until [ADR-0060](ADR-0060-the-first-authority-starts-the-organisation-in-the-app-and-the-work-pack-folder-is-chosen-in-the-window.md)). The key
  holder sends the keys by any channel and reads the code aloud to the Authority, who checks
  that the keys arrived unchanged, as SSH users compare a host key's fingerprint. The code is
  not part of the copied text.
- `pin_authority(directory, fingerprint_code)` refuses a file over 64 KiB
  (`kotev_crypto::directory::MAX_DIRECTORY_BYTES`) as `invalid` before it calls
  `App::enrol`, which never replaces a pinned key (`RePin::Refuse`). It maps the refusals the
  key holder can act on to their own codes: `code_mistyped` (the code is malformed or fails its
  checksum), `code_mismatch`, `not_listed`, `already_pinned`, and `directory_refused` (the file
  does not parse, is not canonical, has an unknown version, a bad signature, no single
  Authority, a duplicate or too many devices). Any other error crosses as its kind, as before.

**Least privilege.** `build.rs` declares seven commands in the `AppManifest`. Only the
`main-window` set in `permissions/windows.toml` grants `allow-this-pc` and
`allow-pin-authority`; the Final Polish window gets neither.

**Bytes as a JSON array.** Under the isolation pattern, Tauri encrypts every payload in the
isolation frame and sends the ciphertext as a JSON array of numbers anyway, so a raw body
would save nothing in transit. It would also change the interface's one `Transport` shape,
and it would put the code in a header next to the payload the hook checks. A base64 string
needs an encoder in the web view and a decoder in the shell. The array is the form the
existing hook can check exactly: an array of at most 65,536 elements, each an integer from 0
to 255. Serde's `Vec<u8>` refuses anything else again in Rust. The cost is size: a 64 KiB
directory crosses as about 256 KB of JSON, once per enrolment.

**The isolation hook** (`apps/desktop/isolation/index.js`) passes `this_pc` only with no
argument, and `pin_authority` only with exactly `directory`, checked as above, and
`fingerprintCode`, which must be 32 ASCII letters and digits. On the interface side the branded
`CodeSymbols` type in `schema.ts` strips spaces and dashes and checks that shape, and
`pinAuthority` takes only a parsed code; the core ignores case.

**The screen** (`apps/desktop/src/features/enrolment/EnrolScreen.tsx`):

- `/enrol` sits outside the shell, with the product name, the language and theme controls and
  the privacy line, because there is no key holder to show yet. A layout route asks for the
  session before any other screen and sends `not_enrolled` to `/enrol`; `/enrol` sends an
  enrolled PC home. After a pin the session is fetched again and the PC goes home.
- A refusal crosses as `{code, message}` and is parsed with Zod into a `CoreRefusal`. A failure
  of any other shape is passed on as it came.
- The code is checked out of band, as Signal users compare safety numbers: the help text says to
  type the code as heard and never to take it from a message that came with the file. Paste is
  not blocked, so that people who paste from an assistive tool can still enrol (WCAG 2.2 SC
  3.3.8).
- The form follows WCAG 2.2 AA: visible labels; hints and errors tied by `aria-describedby`;
  `aria-invalid`; a problem summary that takes focus on submit and links to each field; errors
  in words with the octagon, never colour alone; `autocomplete="off"`, `spellcheck={false}`
  and `autoCapitalize="characters"` on the code. The screen refuses a missing file, a file over
  64 KiB, an empty code and a code that is not 32 letters and digits before it sends anything.

The error screen was rejected because it renders inside a failed route, with no place to keep
the form's state across a retry. A reply type with outcomes was rejected because every other
command fails through `CommandError`, which the interface now parses in one place.

## Consequences

- Good, because a new PC enrols from the app on every platform the shell builds on, and each
  refusal the runbook lists has its own message and recovery step on screen.
- Good, because the code never travels with the keys or the file, and the screen says why.
- Good, because the bytes are checked three times on the way in: by the screen, by the
  isolation hook, and by `pin_authority` before the core reads them.
- Bad, because the core cannot tell a code a person typed from one that script in the web view
  computed from the directory's own key. The check rests on the web view running only the
  app's bundle: the CSP, the isolation pattern and the navigation lock of ADR-0023.
- Bad, because the 64 KiB limit is written in three places: `kotev-crypto`, the isolation hook
  and the screen. A change to the core's limit needs both copies changed. The hook's test and
  the screen's test pin 64 KiB.
- Bad, because the Authority's side (add the PC, sign the next serial, read the code) has no
  screen. Its runbook steps still say "not available in the app yet".
- Bad, because replacing a pinned Authority key (`RePin::Confirmed`) has no screen. The
  `already_pinned` message points to the replace-the-Authority runbook.
- Neutral, because an enrolled PC never sees the screen, so `already_pinned` shows only if
  another pin lands while the screen is open. It is mapped because the runbook lists it.
- Neutral, because the shell's 64 KiB check cannot be told apart from the core's own from
  outside: both refuse with `invalid` and pin nothing. It spares the store a read.
- Neutral, because `ErrorCode` grows five variants that only `pin_authority` produces.

## Confirmation

- `apps/desktop/src-tauri/tests/enrolment.rs`:
  `uc_16_this_pc_shows_the_public_keys_the_authority_lists_and_the_code_that_checks_them`,
  `adr_0015_a_pc_the_authority_listed_pins_its_key_with_the_code_read_aloud`,
  `adr_0015_each_refusal_crosses_as_its_own_code_and_pins_nothing`,
  `adr_0015_a_pc_that_trusts_one_authority_refuses_another_authoritys_key` and
  `adr_0015_a_file_over_the_directory_size_limit_is_refused_as_invalid_and_pins_nothing`.
- `tests/contract.rs` commits `this_pc.json` and `errors.json`, which holds every error code the
  core sends, from the real types, and `src/bindings/fixtures.test.ts` parses both with the Zod
  schemas.
- `src/bindings/isolation.test.ts`:
  `adr_0039_passes_the_enrolment_commands_with_directory_bytes_and_a_32_symbol_code` and
  `adr_0039_reroutes_a_directory_that_is_not_bytes_or_is_over_64_kib_and_a_code_of_another_shape`.
- `src/bindings/contract.test.ts`:
  `adr_0039_a_refusal_with_a_known_code_reaches_the_interface_as_that_code`,
  `adr_0039_anything_else_that_fails_is_passed_on_as_it_came` and
  `adr_0039_refuses_public_keys_that_are_not_a_pcs_and_a_code_of_another_shape`.
- `src/features/enrolment/enrolment.test.tsx`:
  `adr_0015_an_unenrolled_pc_opens_on_the_enrolment_screen_not_the_error_screen`,
  `adr_0015_an_enrolled_pc_never_sees_the_enrolment_screen`,
  `uc_16_shows_this_pcs_public_keys_and_copies_them_with_a_visible_confirmation`,
  `adr_0015_a_code_typed_as_heard_pins_the_key_and_goes_home`, one
  `adr_0015_refused_as_<code>_shows_its_message_and_recovery_and_focuses_the_summary` per
  refusal,
  `adr_0015_a_missing_file_a_file_over_64_kib_or_a_short_code_is_refused_before_anything_is_sent`,
  `adr_0015_the_whole_path_works_from_the_keyboard`, and axe in English and French with a
  refusal on screen.
