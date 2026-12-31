# Reference Library v1

Verbatim official government legislation and open-licensed regulatory standards for KotevIQ's signed Reference Library (`FR-94`, [ADR-0093](../docs/adr/ADR-0093-the-reference-library-is-one-signed-file-that-is-searched-apart-and-never-counts-as-proof.md)).

- Fetch date: `2026-12-31`
- Total UTF-8 text size: `778,198` bytes across 6 sources (`5` English, `1` French)
- Keep `reference-library/v1/` containing **only** `sources.json` and its listed `.txt` files; `kotev-licence library` rejects unlisted files.

## Included Sources & Licences

| File | Name | Jurisdiction | Effective date | Licence / Rights basis | Upstream source | Bytes | SHA-256 |
| --- | --- | --- | --- | --- | --- | ---: | --- |
| `uk-procurement-act-2023.txt` | UK Procurement Act 2023 (c. 54, Parts 1-4 & Schedules) | United Kingdom | `2025-02-24` | Open Government Licence v3.0 (`OGL-UK-3.0`; *"Contains public sector information licensed under the Open Government Licence v3.0."*) | `https://www.legislation.gov.uk/ukpga/2023/54/data.xml` | 177,541 | `49273129f1b35ca91fa3590afff4943e534b2622bc79575e7f18e5bbbc9c1944` |
| `eu-directive-2014-24-en.txt` | EU Public Procurement Directive 2014/24/EU (EN, Articles 1-73) | European Union | `2014-04-17` | Commission Decision 2011/833/EU (source acknowledgment required) | `https://publications.europa.eu/resource/celex/32014L0024` (Cellar REST API, `Accept-Language: eng`) | 207,942 | `2e45cb5cc9b6bd70ab8710e692498cb0af6481e8dbbeb2e3fb854b5f3b0aff32` |
| `eu-directive-2014-24-fr.txt` | Directive 2014/24/UE sur la passation des marchés publics (FR, Articles 1-73) | European Union | `2014-04-17` | Commission Decision 2011/833/EU (source acknowledgment required) | `https://publications.europa.eu/resource/celex/32014L0024` (Cellar REST API, `Accept-Language: fra`) | 232,465 | `4c489143d1f702dd0994a8aca71495ff9511952728e6d2a682c78659a459efd6` |
| `us-osha-29cfr1926-subpart-c.txt` | US OSHA 29 CFR 1926 Subpart C | United States | `2026-12-28` | Public Domain (17 U.S.C. § 105) | `https://www.ecfr.gov/api/versioner/v1/full/2026-12-28/title-29.xml?part=1926&subpart=C` | 15,624 | `cddd82a39d1c0f922f087fdb1f6fde62cf929bed832065f560e7ef0e16749953` |
| `us-far-part14-sealed-bidding.txt` | US FAR 48 CFR Part 14 Subpart 14.2 | United States | `2026-12-28` | Public Domain (17 U.S.C. § 105) | `https://www.ecfr.gov/api/versioner/v1/full/2026-12-28/title-48.xml?part=14&subpart=14.2` | 35,120 | `d02bb949538572fb6182ab267197f7d51593010d51af81c1ce4292ae72a4a5ef` |
| `nigeria-public-procurement-act-2007.txt` | Nigeria Public Procurement Act 2007 (Act No. 14) | Nigeria | `2007-06-04` | Public Domain (Nigerian Copyright Act 2022 s.3(1)(b)) | `https://ngfrepository.org.ng:8443/jspui/bitstream/123456789/7127/1/Public-Procurement-Act-2007pdf.pdf` | 109,506 | `ae98a558517c1d642764216b1f0430bdefc591133af880aac716fcf7262358d5` |

> Note: In `us-far-part14-sealed-bidding.txt`, the body of *Table 14-1 (Uniform Contract Format)* was omitted by upstream eCFR XML text extraction; the heading remains intact.

## Excluded Sources

- **World Bank Procurement Regulations for IPF Borrowers (Sixth Edition, Feb 2025):** Excluded after inspecting the copyright page of the PDF, which restricts reproduction to *non-commercial purposes* and forbids modification.
- **ISO standards (e.g., ISO 9001, ISO 14001, ISO 45001):** Proprietary; redistribution is prohibited.

## Sign & Verify

```sh
# Offline on the vendor signing machine
cargo run -p kotev-licensing --bin kotev-licence -- library \
  --key <vendor-private-key> \
  --from reference-library/v1 \
  --number 1 \
  --out reference-library-v1.library \
  --notice-out reference-library-latest.json \
  --published-on 2026-12-31

cargo run -p kotev-licensing --bin kotev-licence -- verify-library \
  --pubkey <vendor-public-key-hex> \
  --file reference-library-v1.library \
  --notice reference-library-latest.json
```

Publish `reference-library-latest.json` at `https://<updater-host>/reference-library-latest.json` (or configure `library_notice_url` in `settings.json`, bundle `reference-library.notice.json` beside the app, or place `reference-library-notice.json` in the shared Work Pack folder).
