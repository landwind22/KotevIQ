# How to make a Reference Library

Use this guide when you are the vendor and want to give customers public standards and laws that a search shows
beside their own documents. The library is one signed file. The app reads no other.

## Before you start

- You need the vendor's private key file, on a machine that stays offline. It is the key that signs licences
  ([how to issue a licence](issue-a-licence.md)).
- Check for each text that its licence lets you pass it on. A standard that people buy, such as an ISO standard, does
  not. Free to read is not free to pass on.
- Save each text as a plain text file in UTF-8. The tool reads no PDF and no Word file.

## Make the file

1. Put the texts in one folder of their own.
2. Add a file `sources.json` to the folder, with one entry for each text:

   ```json
   [
     {
       "file": "procurement-act.txt",
       "name": "Public Procurement Act 2024",
       "licence": "Open Government Licence 3.0",
       "redistribution": "allowed with attribution",
       "jurisdiction": "Exampleland",
       "effective_date": "2025-07-01"
     }
   ]
   ```

   Leave out `jurisdiction` for a text that holds in every country, and `effective_date` when it has none. The layout
   check takes the rules of a country only for a tender that names it, so write the name as your customers write it in a
   tender.
3. Sign the library (and optionally a signed update notice):

   ```
   kotev-licence library --key <private key file> --from <folder> --number 3 --out <name>.library --notice-out reference-library-latest.json --published-on 2026-12-31
   ```

   Give each library a higher number than the one before. The app refuses a lower one. The tool refuses a text that
   `sources.json` does not name, an entry without its file, and a source without a licence or its rights. It never writes over
   a file. The repository's curated open-licensed v1 corpus sits in `reference-library/v1/`.
4. Verify the signed bundle and notice against the vendor's public key:

   ```
   kotev-licence verify-library --pubkey <hex public key> --file <name>.library --notice reference-library-latest.json
   ```

5. Read the report of the tool. It names the number of sources.
6. Install the file on a PC with a release build and search for a sentence that you know is in it.

## Send it to the customer

Send the file to the Authority. It holds no secret. Optionally publish `reference-library-latest.json` at
`https://<update-server>/reference-library-latest.json`, bundle `reference-library.notice.json` beside the app, or put
`reference-library-notice.json` in the shared Work Pack folder. Each PC then shows a notice when a newer library exists
and clears it once installed. Each person installs it on their own PC: they open **This PC** at the foot of the window,
then **Reference Library**, and choose **Choose a library file** (or **Check for a newer library** to ask again).

## Correct or withdraw a source

A library replaces the one before as a whole. To correct a text or take one out, change the folder and
`sources.json`, sign a library with a higher number, and send it. The old text stays on each PC until somebody installs the new
file there.
