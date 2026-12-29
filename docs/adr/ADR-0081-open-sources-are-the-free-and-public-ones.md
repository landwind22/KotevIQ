---
status: accepted
date: 2026-12-29
decision-makers: repository owner. The check of what ships is by the engineering lead (an AI agent).
---

# "Open sources" are the free and public ones, and KotevIQ needs nothing else

## Context and Problem Statement

The client asks that only the Bid Manager and the Authority challenge "information sourced from open sources". KotevIQ
read that as every text from outside the own files, the online assistant included. The repository owner has now said what
it means: libraries, models and publicly available resources that are not proprietary and not commercial, that the
project needs, and that cost nothing.

## Decision Outcome

1. **An open source is a public resource that anybody may use for free,** for example a published standard in the Reference
   Library, or a model with an open licence. An online assistant of a commercial provider is not one.
2. **Flags do not depend on this.** The Bid Manager and the Authority can flag a text whatever its source is (ADR-0076). The
   narrower meaning takes nothing away.
3. **Everything that KotevIQ needs in order to work is an open source in this sense.** What was checked on 29 December 2026:

   | Part | Licences | Where it is held |
   |---|---|---|
   | Rust crates | MIT, Apache-2.0, BSD, ISC, Zlib, MPL-2.0 and similar | `deny.toml`. CI refuses any other |
   | Packages in the window | MIT for 42 of 45, and 0BSD, Apache-2.0 or MIT, and Unlicense | `pnpm licenses list --prod` |
   | Packages that read documents | MIT, BSD, Apache-2.0, MPL-2.0, PSF and similar | Metadata of the packaged worker. PyInstaller, which builds it, is under GPL-2.0 with an exception for what it builds |
   | AI models with a pinned file | MIT, Apache-2.0, CDLA-Permissive-2.0 | `governance/ai_risk_manifest.yaml` |

4. **What costs money is optional and off until somebody sets it up:** an online assistant, an SMS gateway, and hosted
   storage in place of a shared folder.
5. **"Not commercial" means that nobody has to pay, whoever made it.** A company can publish an open source: Alibaba Cloud
   gives Qwen3-8B away under Apache-2.0. What the same company sells, such as an online assistant, is not one. A licence that
   forbids commercial use, such as CC BY-NC, stays out, because the companies that use KotevIQ are commercial.

### Consequences

- Good: the client can read in one place what the app rests on.
- Bad: CI checks the licences of the Rust crates only. Nobody is told when a package of the window or of the document reader
  changes its licence.
- Bad: free is not the same as without duties. The installer has to carry the licence notices, and it does not yet (G-16).
