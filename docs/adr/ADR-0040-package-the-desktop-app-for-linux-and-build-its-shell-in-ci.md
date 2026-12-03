---
status: accepted
date: 2026-12-03
decision-makers: engineering lead (an AI agent), at the repository owner's request to close the open issues with current industry practice. The owner has not reviewed this record.
---

# Package the desktop app for Linux, build its shell in CI, and make the shipped bundle the default build

## Context and Problem Statement

[ADR-0036](ADR-0036-run-the-desktop-app-on-linux-with-the-secret-service.md) made the desktop
app run on the Debian 12 GNOME workstation, with its keys in the Secret Service. It left three
gaps:

- There was no Linux package. The app ran only from `target/debug`.
- No CI job compiled the shell on any platform. `src/shell.rs`, Tauri's GTK tree and the
  `dbus-secret-service` store built only on a developer's machine, and cargo-deny never saw the
  Linux tree. The comments that said the Windows job built the shell were wrong: `verify.sh`
  never turns the `shell` feature on.
- `pnpm build` bundled the sample tenders, while Tauri's `beforeBuildCommand` called
  `build:shell`, which did not. A build run by habit produced the wrong bundle.

How does a developer get an installable Linux package, how does CI keep the shell compiling and
tested, and what does the supply-chain gate say about the Linux tree?

## Considered Options

**The interface build.**

- `build` builds the bundle the app ships, and the sample build gets an explicit name.
- Keep `build` as the sample build and document the trap.

**The Linux package.**

- A `.deb` and an AppImage from Tauri's own bundler, with the AppStream metainfo installed
  through the bundler's `files` maps.
- A Flatpak manifest. It needs its own runtime, a sandbox permission for the Secret Service
  and a separate build tool, for one developer machine.
- No package: keep building from the runbook.

**The placeholder updater key.** `createUpdaterArtifacts` is on, so bundling asks for the
updater's private key, and `build.rs` refuses any optimised build while the public key is the
placeholder ([ADR-0023](ADR-0023-desktop-composition-root-is-plain-rust-with-tauri-behind-a-feature.md)).

- Build a debug package with the Tauri CLI's `--no-sign` flag. The configuration does not change.
- A second configuration file that turns `createUpdaterArtifacts` off for local builds.
- A throwaway updater key pair on the developer's machine.

**CI.**

- A separate `linux-shell` job on `ubuntu-24.04`.
- The shell inside `scripts/verify.sh`, so every developer machine needs the WebKitGTK headers,
  which ADR-0023 refused.

**cargo-deny on the Linux tree.**

- Keep the Linux shell tree out, as `deny.toml` did.
- Run the Linux check with every feature, and accept its three known findings by name.

## Decision Outcome

**The interface build.** In `apps/desktop/package.json`, `build` is `vite build --mode shell`
and `build:sample` is `vite build`. `build:shell` is removed, and `beforeBuildCommand` calls
`pnpm run build`. `dev` still serves the sample data in a browser and `dev:shell` still serves
the shell's bundle to `tauri dev`: a browser has no Tauri transport, so the sample data is the
only thing `dev` can show.

**The Linux packages.** `tauri.conf.json` lists `deb` and `appimage` beside `nsis` and `msi`. The
bundler keeps only the targets of the platform it runs on, so the Windows release build, which
passes `--bundles nsis,msi`, is unchanged. The bundle also gains:

- `category` `Business`, which the desktop entry writes as `Categories=Office;`;
- a `shortDescription` and a `longDescription` for the `.deb` description and the desktop
  entry's comment, in place of the crate's description, which no user should read;
- `linux.deb.depends` `libdbus-1-3`, because the Secret Service store links libdbus. The Tauri
  CLI adds `libwebkit2gtk-4.1-0` and `libgtk-3-0` itself;
- `src-tauri/linux/com.kotev.desktop.metainfo.xml`, an AppStream 1.0 component installed in
  `/usr/share/metainfo/` by both packages, so software centres show the app's name, summary and
  description.

A developer builds both packages with the Tauri CLI 2.12.6, the release that matches
`tauri-utils` 2.10.4 in `Cargo.lock`:

```
cargo tauri build --debug --features shell --bundles deb,appimage --no-sign
```

`--no-sign` is the Tauri CLI's own switch for a build with no signing key. It changes nothing in
the repository, so the release path keeps every check it had. The package holds a debug build,
because `build.rs` still refuses an optimised one.

**What stays blocked.** These need the release work, not a developer package:

- an optimised package, until the release updater key replaces the placeholder (ADR-0023);
- a Linux release job and updater artifacts for Linux. `release-build.yml` builds Windows only;
- an AppImage fit to release. The bundler downloads AppRun, linuxdeploy (release `07333c6`) and
  the linuxdeploy AppImage plugin (release `continuous`) from GitHub with no checksum check.
  When the plugin's download failed on the workstation, the bundler went on with an older
  built-in plugin and only logged it. A release build would need the tools fetched with pinned
  checksums, as CI fetches its tools. The AppImage also copies 389 libraries, WebKitGTK and GTK
  among them, from the machine that builds it, so it inherits that machine's library versions.

**CI.** The `linux-shell` job in `ci.yml` installs `libwebkit2gtk-4.1-dev`, `libdbus-1-dev`,
`gnome-keyring` and `dbus-daemon`, then runs clippy with warnings as errors and the tests of
`kotev-desktop --features shell`. Last, it starts a private session bus with
`dbus-run-session`, starts GNOME Keyring in it with a new login keyring, and runs the ignored
tests in `tests/secret_service.rs` against it. The keyring's password is a fixed throwaway
word: given an empty one, GNOME Keyring creates no login keyring and sets no `default` alias, so
the store finds no collection. The job uses the same pinned actions, read-only permissions,
toolchain step and Rust cache as the `verify` job.
Running its steps on the workstation found one clippy error no CI run could have shown:
`WebKitGTK` in a doc comment of `src/shell.rs`. The name joins `doc-valid-idents` in
`clippy.toml`, beside `SQLCipher` and `OpenSSL`.

**cargo-deny.** The Linux check runs with every feature, so it now covers the shell, its GTK
tree and `dbus-secret-service`. It is a superset of the default-feature run it replaces. Its
three known findings are accepted by name in `deny.toml`:

- RUSTSEC-2024-0429 (`glib` 0.18.5, unsound) and RUSTSEC-2024-0370 (`proc-macro-error` 1.0.4,
  unmaintained), with the VEX statements already in `docs/security/vex/`. Both crates come from
  Tauri's GTK 3 tree, and both entries go when Tauri leaves gtk-rs 0.18;
- `target-lexicon`'s `Apache-2.0 WITH LLVM-exception`, as a per-crate licence exception. The LLVM
  exception only relaxes Apache-2.0's terms for code compiled into a binary, and the crate is a
  build-time dependency of `system-deps`, so none of it is in the app.

The two VEX statements stay true because the Linux packages are developer builds that KotevIQ
does not publish. A Linux release would first need a reachability analysis for `glib` in place
of "code not present".

## Consequences

- Good, because `pnpm run build` now builds what the app ships, and the sample bundle has to be
  asked for by name.
- Good, because a developer can install the app on Linux with `apt`, which resolves the
  WebKitGTK, GTK and D-Bus libraries, and remove it the same way.
- Good, because CI compiles, lints and tests the shell for the first time, and runs the
  Secret Service tests that ADR-0036 could run only on a desktop session.
- Good, because cargo-deny now audits the Linux shell tree, so a new advisory, licence or source
  in it fails the gate.
- Bad, because the new job adds a WebKitGTK build to every pull request. Its first run is not
  measured yet.
- Bad, because the packages hold a debug build, larger and slower than a release one: 34 MiB
  for the `.deb` (141 MiB installed) and 123 MiB for the AppImage. A debug build also tries,
  at every start, to write `../src/bindings/commands.ts` relative to its working folder
  (`src/shell.rs`). The write fails today, before any file is written (ADR-0036).
- Bad, because the AppImage tools are fetched unverified, which is acceptable only for a package
  that never leaves the developer's machine.
- Bad, because the desktop targets' cargo-deny run now warns that the three Linux-only entries
  were not encountered. The warnings do not fail it.
- Neutral: the `.deb` maintainer field reads `kotev`, from the identifier. Setting `publisher`
  would also change the Windows installer's manufacturer, which belongs to the release work.
- Neutral: the window still opens on "This screen could not load" on a new PC, because there is
  no enrolment screen yet (ADR-0036).

## Confirmation

- `pnpm run build` leaves no line naming the sample tender "Coastal gas pipeline" in
  `dist/assets/*.js`, and `pnpm run build:sample` leaves one.
- The `linux-shell` job's three `run` steps pass on the workstation with no display, read
  from `ci.yml` and run in order. With an empty keyring password, both Secret Service tests fail
  with `PortError { kind: Denied, context: "os secret store" }`. The job has not run in CI yet.
- `cargo deny --locked --all-features --target x86_64-unknown-linux-gnu check` reports the same
  findings as the desktop targets' run. With the `deny.toml` from before this record, it also
  reports RUSTSEC-2024-0370, RUSTSEC-2024-0429 and `target-lexicon`'s licence.
- `appstreamcli validate` accepts the metainfo file.
- `dpkg-deb -I` on the package shows `Depends: libdbus-1-3, libwebkit2gtk-4.1-0, libgtk-3-0`,
  and `dpkg-deb -c` lists the binary, the desktop entry, the icons and the metainfo file.
  `desktop-file-validate` accepts the desktop entry.
- The binary from the `.deb`, the extracted AppImage's `AppRun` and the AppImage file itself,
  each started on the workstation with its own data folder and a throwaway GNOME Keyring on a
  private session bus, stayed up for 20 seconds, opened one window titled `KotevIQ` and filed two
  items in that keyring.
