"""Smoke-tests the packaged worker and verifies Pillow's ImageMath modules are excluded.

Usage, from `worker`, with Docling and `--group packaging` installed:
python tests/smoke_packaged.py dist/kotev-worker/kotev-worker
"""

from __future__ import annotations

import base64
import hashlib
import json
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

import pdf_samples

CLAUSE = "The contractor shall hold a valid ISO 9001 certificate."
FORBIDDEN_PILLOW_MODULES: tuple[str, ...] = ("PIL.ImageMath", "PIL._imagingmath")
FORBIDDEN_PILLOW_MARKERS: tuple[str, ...] = ("imagemath", "_imagingmath")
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


def _is_forbidden_pillow_name(name: str) -> bool:
    lowered = name.lower()
    return any(marker in lowered for marker in FORBIDDEN_PILLOW_MARKERS)


def assert_no_pillow_imagemath_files(bundle_dir: Path) -> None:
    found = sorted(
        str(path.relative_to(bundle_dir))
        for path in bundle_dir.rglob("*")
        if _is_forbidden_pillow_name(path.name)
    )
    if found:
        raise SystemExit(f"packaged worker still contains forbidden Pillow ImageMath files: {found}")


def assert_no_pillow_imagemath_in_archive(worker: Path) -> None:
    binary = worker if worker.is_file() else worker.with_name(f"{worker.name}.exe")
    if not binary.is_file():
        raise SystemExit(f"packaged worker binary not found: {worker}")
    from PyInstaller.archive.readers import CArchiveReader  # noqa: PLC0415

    archive: Any = CArchiveReader(str(binary))
    leaked = sorted(name for name in archive.toc if _is_forbidden_pillow_name(name))
    modules: set[str] = set()
    for name, entry in archive.toc.items():
        if entry[-1] in ("z", b"z"):
            embedded: Any = archive.open_embedded_archive(name)
            modules.update(embedded.toc.keys())
    if "PIL.Image" not in modules:
        raise SystemExit(f"packaged worker PYZ is missing PIL.Image; inspected {len(modules)} modules")
    leaked.extend(sorted(mod for mod in modules if _is_forbidden_pillow_name(mod)))
    if leaked:
        raise SystemExit(f"packaged worker archive contains forbidden Pillow entries: {leaked}")


def main() -> None:
    worker = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as folder:
        requests: list[tuple[str, dict[str, object], str]] = [
            ("redact_pii", {"text": "Contact ada@example.com"}, "[EMAIL]"),
            ("build_docx", {"paragraphs": [{"runs": [{"text": "Smoke"}]}]}, "sha256"),
        ]
        built_files = samples(Path(folder))
        scan_pdf = next(path for path in built_files if path.name == "scan.pdf")
        scan_png = next(path for path in built_files if path.name == "scan.png")
        requests += [("parse", {"path": str(path)}, CLAUSE) for path in built_files]
        requests.append(
            (
                "render_crop",
                {"path": str(scan_pdf), "page": 1, "bbox": [0.0, 0.0, 1.0, 0.5], "max_width": 480},
                "png_base64",
            )
        )
        requests.append(
            (
                "render_crop",
                {"path": str(scan_png), "page": 1, "bbox": [0.0, 0.0, 1.0, 0.5], "max_width": 480},
                "png_base64",
            )
        )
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
                if method == "render_crop":
                    result = reply["result"]
                    png = base64.b64decode(result["png_base64"], validate=True)
                    if not png.startswith(b"\x89PNG\r\n\x1a\n") or png[12:16] != b"IHDR":
                        raise SystemExit(f"{method} {number}: invalid PNG header")
                    ihdr_w, ihdr_h = struct.unpack(">II", png[16:24])
                    if (ihdr_w, ihdr_h) != (result["width"], result["height"]):
                        raise SystemExit(f"{method} {number}: PNG dimensions mismatch")
                    if hashlib.sha256(png).hexdigest() != result["sha256"]:
                        raise SystemExit(f"{method} {number}: PNG sha256 mismatch")
                name = Path(str(params.get("path", ""))).name
                print(f"{method} {name}: ok, {time.monotonic() - started:.1f} s", flush=True)
            process.stdin.close()
        if process.returncode != 0:
            raise SystemExit(f"worker exited with code {process.returncode}")
    assert_no_pillow_imagemath_files(worker.parent)
    assert_no_pillow_imagemath_in_archive(worker)
    print("packaging check: PIL.ImageMath and PIL._imagingmath excluded", flush=True)


if __name__ == "__main__":
    main()
