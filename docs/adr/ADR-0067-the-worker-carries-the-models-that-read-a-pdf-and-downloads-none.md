---
status: accepted
date: 2026-12-26
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# The worker carries the models that read a PDF, and downloads none

## Context and Problem Statement

Most tenders arrive as PDFs, and some of those are scans. The part of the worker that opens them had never
run. Reading its code showed more than a missing test:

- Docling downloads its models from the internet the first time it opens a PDF. On a PC with no connection
  no PDF would open, and on any other the app would fetch unpinned files while it holds a tender.
- Presidio, the detector of personal data, does the same with its language model.
- The package of the worker lacked modules and data files that a PDF needs. An installed app would have
  refused every PDF, while the same file opened from the source.
- Text recognition was set to Chinese, Docling's own default.
- Every request to the worker had 60 seconds, and the app asked for each file twice, so each PDF was
  converted twice.
- The app threw away the count of pages that nobody could read (FR-80).
- Folder indexing ran on the thread that sends the reminders. A folder of PDFs would have held them up.

## Decision Outcome

1. **The packaged worker carries the models.** `worker/models.json` names each file, its address and its
   SHA-256. `worker/fetch_models.py` downloads and checks them for a build. The app never downloads one.
   Without the models the worker says that it does not support PDFs and images. Presidio runs only when its
   language model is installed. No model ships, so the worker redacts by its own rules and says so.
2. **One recogniser reads French and English scans:** PP-OCRv6 small through ONNX Runtime. Tesseract is no
   longer a second choice, because it made the result depend on what else a PC has installed.
3. **The worker sorts the pages before it reads them.** A page with text is read from that text. A page
   without any, or with a few characters over a picture that fills it, is recognised as a whole. Docling's
   own way recognises a page in regions, which cut lines in two.
4. **Docling runs on the processor only**, so that a tender reads the same on every PC.
5. **One file may take 30 minutes.** The worker reads ten pages at a time and starts no new part after 25
   minutes. It returns what it has, and the rest counts as unreadable. The files in a ZIP pack share that
   time. The worker keeps the last file it read, so asking twice converts once. It runs at low priority.
6. **A page without words that is not blank counts as unreadable**: a photo, a drawing, or a scan nobody can
   read. So does a page Docling did not get through. The upload says how many there are, and the document
   keeps the number. The blank back of a scanned sheet does not count.
7. **Indexing has a thread of its own.** It ends before the next file when the person is back at the PC.

### Consequences

Measured on 26 December 2026 on one Linux laptop (i7-1355U, 16 GB), on PDFs that the tests make:

| | Pages with text | Scanned pages, 200 dpi |
|---|---|---|
| Clauses read word for word | 250 of 250 | 99 of 100 |
| Time for one page | 1.3 s | 5.5 s |
| Most memory used | 1.8 GB | 2.8 GB |

- Good: `worker/tests/test_docling.py` reads typed, French, scanned, stamped, mixed, locked and damaged
  files and refuses every call to another machine.
- Good: `fr_01_a_pdf_becomes_requirements_with_their_pages_and_clauses` takes a PDF through the app. It
  passed with the packaged worker and no network.
- Good: CI's `read-pdfs` job runs these PDF tests on Linux and Windows, builds the package on both, and asks
  it for a file of each kind. It first passed on 27 December 2026.
- Bad: nobody has opened a PDF in an installed app on Windows. No installer exists (G-07).
- Good: `worker/tests/smoke_packaged.py` asks the packaged worker for a file of each kind. It found the
  missing parts, and each release build runs it.
- Good: the regions cost much accuracy. Read that way, only 73 of 125 scanned clauses came out word for word.
- Bad: these scans are clean and straight. Crooked, faint or handwritten pages are not measured. Real
  tenders decide that ([G-06](../production-gaps.md)).
- Bad: a scan of about 270 pages is the most that this laptop reads in 25 minutes. A slower one reads fewer.
  The person sees how many pages are left over, and can split the file.
- Bad: the worker takes 1.9 GB on the disk, 0.4 GB of it models, and about 0.8 GB compressed (Linux
  package, `xz`). Every update carries it again. The size of the Windows package is not measured.
- Bad: 2.8 GB is a lot for a PC with 8 GB, and no such PC has been tried.
- Bad: a slow file holds the indexer until it is done, also when the person comes back. The low priority
  keeps the PC usable.
- Bad: the model for tables carries CDLA-Permissive-2.0 beside Apache-2.0. Counsel reviews it before a
  release ([ADR-0011](ADR-0011-model-and-data-licences.md)).
