# How to publish a release

Use this guide when you are a KotevIQ maintainer with access to the protected `release` environment on
GitHub. **No release has been published yet, so the workflows below have never run.** Expect to correct
them the first time.

## Before the first release

Set these secrets in the `release` environment. The release stops when one is missing, except
`WINDOWS_SIGN_COMMAND`.

| Secret | What it is | How to make it |
|---|---|---|
| `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | The key that signs updates | `pnpm --dir apps/desktop exec tauri signer generate -w <file>` |
| `TAURI_UPDATER_PUBKEY` | Its public key | Printed by the same command |
| `TAURI_UPDATER_ENDPOINT` | The HTTPS address of `latest.json` | The web host you choose |
| `KOTEV_LICENCE_VENDOR_PUBKEY` | The public key that licences are checked with | [How to issue a licence](issue-a-licence.md) |
| `COSIGN_KEY`, `COSIGN_PASSWORD` | The key for the offline signature bundles | `cosign generate-key-pair` |
| `WINDOWS_SIGN_COMMAND` | The command that puts an Authenticode signature on the installer | From your certificate provider. Without it Windows warns that the publisher is unknown |

Keep a copy of the update key and its password in a second safe place. An installed app accepts updates
signed with that key only. If you lose it, every customer must install the next version by hand.

## Publish

1. Set the version in `apps/desktop/src-tauri/tauri.conf.json` and merge it. The version must be higher
   than the last one, or no app takes the update.
2. Push the tag of that version, for example `v0.2.0`. The build refuses a tag that does not match.
   `release.yml` builds, signs and attests the installers, and makes a draft release on GitHub.
3. Check the result as a customer would ([how to verify a release](verify-a-release.md)).
4. Install it on a Windows PC that has the previous version. Open a tender, and send yourself a
   reminder.
5. Publish the draft release. Then put the installer and `latest.json` at the update address. In `latest.json`, `signature` is the
   content of the installer's `.sig` file and `url` is an HTTPS address:

   ```json
   {
     "version": "0.2.0",
     "platforms": {
       "windows-x86_64": { "signature": "<content of the .sig file>", "url": "https://<host>/<installer>" }
     }
   }
   ```

   Each app asks for this file when it opens and once a day. The person decides when to install.

## When a release is bad

Publish a higher version with the fix. An app never installs a lower version, and the signature names
the version, so you cannot offer the old installer under a new number.

Do not tell anybody to install the old version by hand. The first start of a new version can change the
store on the PC, and an older version then refuses to open it. A copy of the data folder from before the
update opens in the old version, but it lacks everything that the PC wrote since. The shared Work Pack
does not hold what stands only on that PC, such as the texts that the Authority rejected (G-38). So do
not leave out step 4 above: it shows that the new version opens the store of the previous one. It does
not show that a PC can go back.
