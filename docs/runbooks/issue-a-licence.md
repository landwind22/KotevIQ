# How to issue a licence

Use this guide when you are the vendor and a customer sends you the code of a PC. A licence names one
key and one PC, and says how many people the organisation may list: five with `core`, seven with
`extended`. The app checks it offline.

## Before you start

You need the vendor's private key file, on a machine that stays offline. To make the key, once:

```
cargo run --release -p kotev-licensing --bin kotev-licence -- new-key <private key file>
```

- Keep a copy of the file in a second safe place. Without it you cannot issue a licence.
- Whoever has the file can issue licences, and a licence cannot be revoked. If it leaks, make a new
  key and publish a new release.
- Put the public key that the tool prints in the release secret `KOTEV_LICENCE_VENDOR_PUBKEY`
  ([how to publish a release](publish-a-release.md)). `kotev-licence public-key <private key file>`
  prints it again.

## Issue the licence

1. Ask the Authority for the code of their PC. They open **Organisation**, find **Licence of this PC**
   and choose **Copy the code**. The code holds the ID of their key and a hash of the PC's ID.
2. Issue the licence:

   ```
   kotev-licence issue --key <private key file> --code <code> --package core \
     --until 2027-12-31 --out <customer>.licence
   ```

   The licence holds to the end of that day in UTC. The tool refuses a mistyped code and never writes
   over a file.
3. Write down the organisation ID that the tool prints. Give it with `--organisation` when you issue a
   licence for another PC of the same customer.
4. Send the file to the customer. It holds no secret. They install it with **Choose a licence file** in
   the same panel.

## Renew or replace

- The app warns the Authority 30 days and 7 days before the end. Issue a new licence with the same
  code and a later day.
- A replacement PC has another code, so it needs its own licence.
