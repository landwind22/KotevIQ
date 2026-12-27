# How to run the desktop app on a Linux workstation

Use this guide to build and start KotevIQ on a Linux developer machine, for example to look at
the screens against a real core. Linux is not a shipped platform: you can build a `.deb` or an
AppImage for your own machine, but KotevIQ does not release one
([ADR-0036](../adr/ADR-0036-run-the-desktop-app-on-linux-with-the-secret-service.md),
[ADR-0040](../adr/ADR-0040-package-the-desktop-app-for-linux-and-build-its-shell-in-ci.md)). A
new PC opens on **Set up this PC**, because it is not enrolled; to go past it you need a signed
directory from the Authority's PC ([how to enrol a PC](enrol-a-pc.md)). To look at the other
screens with sample data instead, run `pnpm dev` in `apps/desktop`.

## Before you start

You need:

- a desktop session with a Secret Service: GNOME Keyring or KWallet, unlocked at login. Without
  one the app refuses to start and writes nothing. It never keeps its keys in a file
  ([ADR-0020](../adr/ADR-0020-protect-local-secrets-with-the-os-data-protection-apis.md));
- the WebKitGTK and D-Bus development packages. On Debian 12 or Ubuntu:

  ```
  sudo apt install libwebkit2gtk-4.1-dev libdbus-1-dev build-essential pkg-config
  ```

- the Rust toolchain from `rust-toolchain.toml`, Node.js and pnpm.

## Build and start

1. Build the interface, from `apps/desktop`. `pnpm run build` builds the bundle the app ships,
   which talks to the Rust core and carries no sample data. `pnpm run build:sample` builds the
   sample-data bundle for a browser instead; never put it in the app.

   ```
   pnpm install
   pnpm run build
   ```

2. Build the app with the interface inside it, from the repository root. Without
   `tauri/custom-protocol` the window loads the development server address instead and shows
   "Could not connect to localhost".

   ```
   cargo build -p kotev-desktop --features shell,tauri/custom-protocol
   ```

3. Start it:

   ```
   ./target/debug/kotev-desktop
   ```

   On stderr it prints its data folder and its Work Pack folder. A start that fails prints its
   reason there and shows it in a message box. While the window is open, the app syncs every
   Work Pack and sends due reminders when it opens and every minute after.

## Build a .deb or an AppImage

The packages hold a debug build: an optimised build is refused while the updater key in
`tauri.conf.json` is a placeholder. They are for your own machine; do not hand them out.

1. Install the interface's dependencies, from the repository root. They include the Tauri CLI:

   ```
   pnpm install
   ```

2. Build both packages, from `apps/desktop`. The CLI builds the interface first with
   `pnpm run build`, and `tauri.conf.json` turns on the `shell` feature. `--no-sign` skips the
   updater signature, which needs the release key. The first AppImage build downloads its tools from
   GitHub, with no checksum check.

   ```
   pnpm exec tauri build --debug --bundles deb,appimage --no-sign
   ```

   The packages are in `target/debug/bundle/deb/` and `target/debug/bundle/appimage/` under
   the repository root.

3. Install the `.deb`, from the repository root. apt installs the WebKitGTK, GTK and D-Bus
   libraries it needs.

   ```
   sudo apt install ./target/debug/bundle/deb/KotevIQ_0.1.0_amd64.deb
   ```

   KotevIQ appears in the applications menu. Remove it with `sudo apt remove kotev-iq`; that
   keeps the data folder and the keyring items (see "Reset this PC").

   Or run the AppImage without installing it:
   `./target/debug/bundle/appimage/KotevIQ_0.1.0_amd64.AppImage`. If it cannot mount itself,
   which needs FUSE, add `--appimage-extract-and-run`.

## What the first start creates

- The data folder: `$XDG_DATA_HOME/KotevIQ`, or `~/.local/share/KotevIQ` when that is unset. It
  holds the encrypted store `kotev.db`, `settings.json`, the Work Pack folder `workpacks/`, and
  the empty file `kotev.lock`. The KotevIQ process that has the folder open holds a lock on
  `kotev.lock`, so only one process uses the folder at a time
  ([ADR-0045](../adr/ADR-0045-one-process-per-data-folder-and-a-sync-folds-only-work-packs-it-does-not-remember.md)).
  Do not delete `kotev.lock` while the app runs: a second process would then lock a new file.
- Two items in the login keyring, labelled `KotevIQ store-key` and `KotevIQ device-identity`,
  each with the attribute `application=KotevIQ`.

To share tenders with other PCs, open **Organisation** and select **Choose the shared folder**
under **Where Work Packs are kept**. The app never replaces an existing `settings.json`, and it
refuses one that does not parse.

## Reset this PC

This deletes every tender on this PC. Close the app first.

1. Delete the data folder: `rm -r ~/.local/share/KotevIQ`.
2. Delete the keyring items: `secret-tool clear application KotevIQ`, or remove them in the
   Passwords and Keys app (Seahorse).

Delete both. If only the keyring items go, the app makes a new key, refuses the old store that
key does not open, and does not start until the data folder is gone too.

## If something goes wrong

| Symptom | Cause | What to do |
|---|---|---|
| A start fails with `this operating system has no secret store the app supports` | No Secret Service answers on the session bus, for example over SSH or in a container | Start it from a desktop session with the keyring unlocked |
| A start fails with `os secret store` | The keyring took longer than two seconds or is locked | Unlock the keyring and start again |
| A start fails with `KotevIQ is already open on this PC` | The app is already open, or a `--deliver-due` reminder run is using the same data folder | Use the window that is already open. If none is open, wait a minute and start again. A process that crashed does not cause this: the operating system releases its lock when it ends |
| The window is blank | A build from before ADR-0036, whose CSP blocked Tauri's isolation frame | Rebuild from the current tree |
| The window shows "Could not connect to localhost" | Built without `tauri/custom-protocol` | Rebuild as in step 2 |
| The window shows **Set up this PC** | This PC is not enrolled | Expected on a new PC. Enrol it as in [how to enrol a PC](enrol-a-pc.md), or use `pnpm dev` to look at the other screens |

## Check that it worked

- The window titled `KotevIQ` opens and stays open.
- `secret-tool search application KotevIQ` lists the two items.
- No file in the data folder contains the store key: the ignored test
  `adr_0020_on_linux_the_app_starts_with_its_keys_in_the_secret_service_and_none_in_a_file` checks
  this; run it with `cargo test -p kotev-desktop --features shell --test secret_service -- --ignored`.
