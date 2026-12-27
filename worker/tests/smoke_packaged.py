"""Asks the packaged worker for each thing the app needs, and fails when one is missing.

Usage, from `worker`, with Docling installed: python tests/smoke_packaged.py dist/kotev-worker/kotev-worker
"""

from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

import pdf_samples

CLAUSE = "The contractor shall hold a valid ISO 9001 certificate."
PAGE: list[pdf_samples.Line] = [
    (72, 770, 20, "Invitation to Tender 2027-014"),
    (72, 720, 15, "4 Quality and safety"),
    (72, 690, 11, CLAUSE),
]


def samples(folder: Path) -> list[Path]:
    """The same clause in every kind of file that Docling reads."""
    import openpyxl  # noqa: PLC0415 - comes with Docling, like the next one
    import pptx  # noqa: PLC0415

    names = ("typed.pdf", "scan.pdf", "scan.png", "page.html", "book.xlsx", "slides.pptx")
    typed, scan, image, page, book, slides = files = [folder / name for name in names]
    typed.write_bytes(pdf_samples.typed([PAGE]))
    scan.write_bytes(pdf_samples.scanned(typed.read_bytes()))
    pdf_samples.images(typed.read_bytes())[0].save(image)
    page.write_text(f"<html><body><p>{CLAUSE}</p></body></html>", encoding="utf-8")
    workbook = openpyxl.Workbook()
    workbook.active["A1"] = CLAUSE
    workbook.save(book)
    deck = pptx.Presentation()
    deck.slides.add_slide(deck.slide_layouts[0]).shapes.title.text = CLAUSE
    deck.save(slides)
    return files


def main() -> None:
    worker = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as folder:
        requests: list[tuple[str, dict[str, object], str]] = [
            ("redact_pii", {"text": "Contact ada@example.com"}, "[EMAIL]"),
            ("build_docx", {"paragraphs": [{"runs": [{"text": "Smoke"}]}]}, "sha256"),
        ]
        requests += [("parse", {"path": str(path)}, CLAUSE) for path in samples(Path(folder))]
        with subprocess.Popen([worker], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as process:
            if process.stdin is None or process.stdout is None:
                raise SystemExit("the worker has no pipes")
            for number, (method, params, expected) in enumerate(requests, start=1):
                started = time.monotonic()
                request = {"jsonrpc": "2.0", "id": number, "method": method, "params": params}
                process.stdin.write(json.dumps(request).encode() + b"\n")
                process.stdin.flush()
                reply: dict[str, Any] = json.loads(process.stdout.readline() or b"{}")
                if expected not in json.dumps(reply.get("result"), ensure_ascii=False):
                    raise SystemExit(f"{method} {number}: {expected!r} is not in {reply}")
                name = Path(str(params.get("path", ""))).name
                print(f"{method} {name}: ok, {time.monotonic() - started:.1f} s", flush=True)
            process.stdin.close()


if __name__ == "__main__":
    main()
