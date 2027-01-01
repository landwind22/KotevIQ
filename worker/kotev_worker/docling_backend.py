"""Docling backend for PDF, PowerPoint, Excel, HTML and images (ADR-0067).

Docling is an optional dependency (`uv sync --extra docling --extra ocr`) that pulls in torch. It
reads a PDF or an image with models from the `models` folder, which `fetch_models.py` fills for a
build. Nothing is downloaded while the worker runs: without that folder those formats are
unsupported.

The built-in backend keeps plain text, Markdown and .docx, so a Docling install changes only the
formats the built-in backend cannot read.
"""

from __future__ import annotations

import gc
import importlib.util
import io
import logging
import math
import os
import time
from collections.abc import Callable, Iterable, Iterator
from dataclasses import dataclass
from functools import cache
from pathlib import Path
from typing import Any, Final

from kotev_worker import ocr, verify_models
from kotev_worker.parse import MAX_PAGES, Document, PageBuilder, Refusal, margin_lines

OFFICE_SUFFIXES: Final = frozenset({".pptx", ".xlsx", ".html", ".htm"})
IMAGE_SUFFIXES: Final = frozenset({".png", ".jpg", ".jpeg", ".tif", ".tiff"})
MODEL_SUFFIXES: Final = IMAGE_SUFFIXES | {".pdf"}
MODELS: Final = Path(__file__).resolve().parent.parent / "models"
MAX_IMAGE_PIXELS: Final = 40_000_000

# A PDF is read a few pages at a time. The last part starts before the time is up and ends within
# PART_SECONDS, inside the 30 minutes that the app gives one file.
PART_PAGES: Final = 10
PART_SECONDS: Final = 4 * 60

# A page is a scan when it shows no text, or little text on top of a picture that fills it, as when an
# office scanner stamps a page number.
STAMP_CHARS: Final = 200
SCAN_COVER: Final = 0.5
# A page without words is blank when less than this share of it differs from the colour of the paper.
INK_SHARE: Final = 0.002
INK_SHADE: Final = 48
INK_SIDE: Final = 400
LOCKED: Final = frozenset({4, 5})  # pdfium: a password is needed, or a certificate
NO_INK_MODES: Final = frozenset({3, 7})  # PDF text rendering modes: invisible, and clip only


def available() -> tuple[DoclingBackend, ...]:
    if importlib.util.find_spec("docling") is None:
        return ()
    if not MODELS.is_dir():
        return (DoclingBackend(None),)
    reason: verify_models.VerificationReason | None = None
    try:
        verified = verify_models.verify_folder(MODELS)
    except verify_models.ModelVerificationError as err:
        reason = err.reason
    if reason is not None:
        logging.getLogger("kotev_worker").error("worker model verification failed: %s", reason)
        return (DoclingBackend(None),)
    return (DoclingBackend(MODELS, manifest_sha256=verified.manifest_sha256),)


@dataclass(frozen=True)
class Part:
    first: int
    last: int
    scan: bool


class DoclingBackend:
    def __init__(self, models: Path | None, *, manifest_sha256: str | None = None) -> None:
        self._models = models
        self.manifest_sha256 = manifest_sha256
        self._converters: dict[bool, Any] = {}
        # Docling's own log lines can quote document text; stderr must not carry any.
        logging.getLogger("docling").setLevel(logging.CRITICAL)
        for name in ("HF_HUB_OFFLINE", "TRANSFORMERS_OFFLINE"):
            os.environ[name] = "1"

    @property
    def suffixes(self) -> frozenset[str]:
        return OFFICE_SUFFIXES if self._models is None else OFFICE_SUFFIXES | MODEL_SUFFIXES

    def read(self, data: bytes, suffix: str, until: float) -> Document:
        if suffix == ".pdf":
            return self._read_pdf(data, until)
        if time.monotonic() > until:
            return Document.unreadable()
        if suffix in IMAGE_SUFFIXES and not _image_fits_pixel_budget(data):
            return Document.unreadable()
        result = self._convert(data, suffix, scan=suffix in IMAGE_SUFFIXES)
        if result is None:
            return Document.unreadable()
        pages = _Pages()
        last = max(len(result.document.pages), 1)
        pages.add(
            result,
            last,
            read=None,
            blank=lambda number: _is_image_frame_blank(data, suffix, number),
        )
        return pages.document()

    def _read_pdf(self, data: bytes, until: float) -> Document:
        import pypdfium2  # noqa: PLC0415 - comes with Docling

        try:
            pdf = pypdfium2.PdfDocument(data)
        except pypdfium2.PdfiumError as error:
            return Document.locked() if error.err_code in LOCKED else Document.unreadable()
        try:
            with pdf:
                if len(pdf) > MAX_PAGES:
                    raise Refusal("too_large")
                pages = _Pages()
                for part in _parts(_is_scan(pdf[index]) for index in range(len(pdf))):
                    if time.monotonic() > until:
                        break
                    result = self._convert(data, ".pdf", scan=part.scan, part=part)
                    # Docling keeps only the pages it got through.
                    read = set() if result is None else {int(page.page_no) for page in result.pages}
                    pages.add(
                        result, part.last, read=read, blank=lambda number: _is_blank(_render(pdf, number))
                    )
                pages.add_unread(len(pdf))
                return pages.document()
        finally:
            gc.collect()

    def _convert(self, data: bytes, suffix: str, *, scan: bool, part: Part | None = None) -> Any:
        from docling.datamodel.base_models import ConversionStatus, DocumentStream  # noqa: PLC0415 - optional

        _apply_image_pixel_cap()
        if scan not in self._converters:
            self._converters[scan] = _converter(self._models, scan=scan)
        # A fixed name: the user's file name never reaches Docling or its logs.
        source = DocumentStream(name=f"document{suffix}", stream=io.BytesIO(data))
        only = {} if part is None else {"page_range": (part.first, part.last)}
        result = self._converters[scan].convert(source, raises_on_error=False, **only)
        succeeded = (ConversionStatus.SUCCESS, ConversionStatus.PARTIAL_SUCCESS)
        return result if result.status in succeeded else None


def _cpu_threads() -> int:
    return max(1, min(4, (os.cpu_count() or 2) // 2))


def _converter(models: Path | None, *, scan: bool) -> Any:
    from docling.datamodel.accelerator_options import AcceleratorDevice, AcceleratorOptions  # noqa: PLC0415
    from docling.datamodel.base_models import InputFormat  # noqa: PLC0415
    from docling.datamodel.pipeline_options import OcrMode, PdfPipelineOptions, RapidOcrOptions  # noqa: PLC0415
    from docling.document_converter import (  # noqa: PLC0415
        DocumentConverter,
        ImageFormatOption,
        PdfFormatOption,
    )

    office = [InputFormat.PPTX, InputFormat.XLSX, InputFormat.HTML]
    if models is None:
        return DocumentConverter(allowed_formats=office)
    options = PdfPipelineOptions(
        artifacts_path=models,
        document_timeout=PART_SECONDS,
        generate_page_images=False,
        # The same processor path on every PC, so that a tender reads the same on each.
        accelerator_options=AcceleratorOptions(device=AcceleratorDevice.CPU, num_threads=_cpu_threads()),
        do_ocr=ocr.available(),
        ocr_options=RapidOcrOptions(
            # One recogniser covers French and English. Docling's own default is Chinese.
            lang=["iso:fr"],
            backend="onnxruntime",
            # Docling's default reads a page in regions, which cuts lines of a scan in two.
            mode=OcrMode.FULL_PAGE if scan else OcrMode.DEFAULT,
            replace_broken_text_layer=True,
        ),
    )
    return DocumentConverter(
        allowed_formats=[InputFormat.PDF, InputFormat.IMAGE, *office],
        format_options={
            InputFormat.PDF: PdfFormatOption(pipeline_options=options),
            InputFormat.IMAGE: ImageFormatOption(pipeline_options=options),
        },
    )


def _parts(scans: Iterable[bool]) -> Iterator[Part]:
    """Runs of pages of one kind, none longer than PART_PAGES. Looks no further than the next page."""
    first, number, kind = 1, 0, False
    for number, scan in enumerate(scans, start=1):
        if number > first and (scan != kind or number - first == PART_PAGES):
            yield Part(first, number - 1, kind)
            first = number
        kind = scan
    if number:
        yield Part(first, number, kind)


def _is_scan(page: Any) -> bool:
    from pypdfium2 import raw  # noqa: PLC0415

    area = max(page.get_width() * page.get_height(), 1.0)
    cover = 0.0
    letters = 0
    kinds = (raw.FPDF_PAGEOBJ_TEXT, raw.FPDF_PAGEOBJ_IMAGE)
    for item in page.get_objects(filter=kinds, textpage=page.get_textpage()):
        if item.type == raw.FPDF_PAGEOBJ_IMAGE:
            left, bottom, right, top = item.get_bounds()
            cover = max(cover, (right - left) * (top - bottom) / area)
        elif raw.FPDFTextObj_GetTextRenderMode(item) not in NO_INK_MODES:
            letters += len(item.extract().strip())
    return letters == 0 or (letters <= STAMP_CHARS and cover >= SCAN_COVER)


def _render(pdf: Any, number: int) -> Any:
    page = pdf[number - 1]
    return page.render(scale=INK_SIDE / max(page.get_width(), page.get_height(), 1.0)).to_pil()


def _apply_image_pixel_cap() -> Any:
    from PIL import Image  # noqa: PLC0415 - comes with Docling

    Image.MAX_IMAGE_PIXELS = MAX_IMAGE_PIXELS
    return Image


def _image_fits_pixel_budget(data: bytes) -> bool:
    image_mod = _apply_image_pixel_cap()
    try:
        with image_mod.open(io.BytesIO(data)) as image:
            frame_count = max(int(getattr(image, "n_frames", 1)), 1)
            if frame_count > MAX_PAGES:
                return False
            for index in range(frame_count):
                if index > 0:
                    image.seek(index)
                width, height = image.size
                if width * height > MAX_IMAGE_PIXELS:
                    return False
    except (image_mod.DecompressionBombError, image_mod.UnidentifiedImageError, OSError, EOFError):
        return False
    return True


def _is_image_frame_blank(data: bytes, suffix: str, number: int) -> bool:
    if suffix not in IMAGE_SUFFIXES:
        return True
    image_mod = _apply_image_pixel_cap()
    try:
        with image_mod.open(io.BytesIO(data)) as image:
            image.seek(number - 1)
            return _is_blank(image)
    except (image_mod.DecompressionBombError, image_mod.UnidentifiedImageError, OSError, EOFError):
        return False


def _is_blank(image: Any) -> bool:
    grey = image.convert("L")
    grey.thumbnail((INK_SIDE, INK_SIDE))
    shades = grey.histogram()
    paper = max(range(len(shades)), key=shades.__getitem__)
    ink = sum(count for shade, count in enumerate(shades) if abs(shade - paper) > INK_SHADE)
    return bool(ink < INK_SHARE * sum(shades))


class _Pages:
    """Puts what Docling made of each part of a file together, page by page."""

    def __init__(self) -> None:
        self._builder = PageBuilder()
        self._scores: dict[int, float] = {}
        self._margins: list[str] = []
        self._next = 1

    def add(self, result: Any, last: int, *, read: set[int] | None, blank: Callable[[int], bool]) -> None:
        """Adds the pages up to `last`. `read` names those Docling got through; None means all."""
        self._scores |= _ocr_scores(result)
        self._margins.extend(_margin_texts(result))
        words = False

        def end_page() -> None:
            nonlocal words
            number = self._next
            done = read is None or number in read
            # No words on a page that is not blank: a photo, a drawing or a scan nobody can read.
            self._builder.end_page(
                readable=done and (words or blank(number)),
                scanned=number in self._scores,
                ocr_used=number in self._scores,
            )
            self._next, words = number + 1, False

        for item, _depth in () if result is None else result.document.iterate_items(traverse_pictures=True):
            provenance = getattr(item, "prov", None)
            number = int(provenance[0].page_no) if provenance else self._next
            while self._next < min(number, last):
                end_page()
            words = _add_item(self._builder, item, result.document) or words
        while self._next <= last:
            end_page()

    def add_unread(self, last: int) -> None:
        """Counts the pages up to `last` that no part reached as unreadable."""
        while self._next <= last:
            self._builder.end_page(readable=False)
            self._next += 1

    def document(self) -> Document:
        return Document(
            self._builder.pages(),
            ocr_confidence=ocr.confidence_percent(self._scores.values()),
            margins=margin_lines(self._margins),
        )


def _ocr_scores(result: Any) -> dict[int, float]:
    """Per-page OCR scores. Docling reports NaN for a page OCR did not touch."""
    pages = getattr(getattr(result, "confidence", None), "pages", None) or {}
    scores = {int(number): float(getattr(page, "ocr_score", math.nan)) for number, page in pages.items()}
    return {number: score for number, score in scores.items() if not math.isnan(score)}


def _margin_texts(result: Any) -> list[str]:
    """The words of each page header and of each page footer, which Docling gives in pieces."""
    if result is None:
        return []
    layers = {_item_types().ContentLayer.FURNITURE}
    items = result.document.iterate_items(traverse_pictures=True, included_content_layers=layers)
    texts: dict[tuple[int, str], list[str]] = {}
    for item, _depth in items:
        provenance = getattr(item, "prov", None)
        place = (int(provenance[0].page_no) if provenance else 0, str(getattr(item, "label", "")))
        texts.setdefault(place, []).append(str(getattr(item, "text", "")))
    return ["\n".join(pieces) for pieces in texts.values()]


@cache
def _item_types() -> Any:
    from docling_core.types import doc  # noqa: PLC0415

    return doc


def _add_item(builder: PageBuilder, item: Any, document: Any) -> bool:
    """Adds the words of `item`, and says whether it had any."""
    doc = _item_types()
    if isinstance(item, doc.TableItem):
        text = str(item.export_to_markdown(doc=document))
    elif isinstance(item, doc.ListItem) and item.enumerated:
        # Docling takes the number off the text, and a tender's clause is known by its number.
        text = f"{item.marker} {item.text}"
    elif isinstance(item, doc.TextItem):
        text = str(item.text)
    else:
        return False
    if isinstance(item, doc.TitleItem):
        builder.heading(0, text, text)
    elif isinstance(item, doc.SectionHeaderItem):
        builder.heading(int(item.level), text, text)
    else:
        builder.body(text)
    return bool(text.strip())
