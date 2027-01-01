"""Docling backend for PDF, PowerPoint, Excel, HTML and images (ADR-0067).

Docling is an optional dependency (`uv sync --extra docling --extra ocr`) that pulls in torch. It
reads a PDF or an image with models from the `models` folder, which `fetch_models.py` fills for a
build. Nothing is downloaded while the worker runs: without that folder those formats are
unsupported.

The built-in backend keeps plain text, Markdown and .docx, so a Docling install changes only the
formats the built-in backend cannot read.
"""

from __future__ import annotations

import base64
import gc
import hashlib
import importlib.util
import io
import logging
import math
import os
import time
from collections.abc import Callable, Iterable, Iterator
from dataclasses import dataclass
from functools import cache
from pathlib import Path, PurePath
from typing import Any, Final, TypeGuard

from kotev_worker import ocr, scan_triage, verify_models
from kotev_worker.parse import (
    DEFAULT_CROP_WIDTH,
    MAX_CROP_HEIGHT,
    MAX_CROP_PNG_BYTES,
    MAX_CROP_WIDTH,
    MAX_PAGES,
    MIN_CROP_WIDTH,
    BlockKind,
    BlockMeta,
    Document,
    NormalizedBbox,
    OcrProvenance,
    PageBuilder,
    PageKind,
    Refusal,
    margin_lines,
    read_bounded,
)

OFFICE_SUFFIXES: Final = frozenset({".pptx", ".xlsx", ".html", ".htm"})
IMAGE_SUFFIXES: Final = frozenset({".png", ".jpg", ".jpeg", ".tif", ".tiff"})
MODEL_SUFFIXES: Final = IMAGE_SUFFIXES | {".pdf"}
MODELS: Final = Path(__file__).resolve().parent.parent / "models"
MAX_IMAGE_PIXELS: Final = 40_000_000
CROP_DPI: Final = 150.0

# A PDF is read a few pages at a time. The last part starts before the time is up and ends within
# PART_SECONDS, inside the 30 minutes that the app gives one file.
PART_PAGES: Final = 10
PART_SECONDS: Final = 4 * 60

# A page without words is blank when less than this share of it differs from the colour of the paper.
INK_SHARE: Final = 0.002
INK_SHADE: Final = 48
INK_SIDE: Final = 400
LOCKED: Final = frozenset({4, 5})  # pdfium: a password is needed, or a certificate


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
        pages = _Pages(manifest_sha256=self.manifest_sha256)
        last = max(len(result.document.pages), 1)
        default_kind: PageKind = "image" if suffix in IMAGE_SUFFIXES else "native"
        page_kinds: dict[int, PageKind] = dict.fromkeys(range(1, last + 1), default_kind)
        pages.add(
            result,
            last,
            read=None,
            page_kinds=page_kinds,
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
                decisions = [scan_triage.triage_pdf_page(pdf[index]) for index in range(len(pdf))]
                page_kinds: dict[int, PageKind] = {
                    idx: decision.kind for idx, decision in enumerate(decisions, start=1)
                }
                pages = _Pages(manifest_sha256=self.manifest_sha256)
                for part in _parts(decision.needs_full_page_ocr for decision in decisions):
                    if time.monotonic() > until:
                        break
                    result = self._convert(data, ".pdf", scan=part.scan, part=part)
                    # Docling keeps only the pages it got through.
                    read = set() if result is None else {int(page.page_no) for page in result.pages}
                    pages.add(
                        result,
                        part.last,
                        read=read,
                        page_kinds=page_kinds,
                        blank=lambda number: _is_blank(_render(pdf, number)),
                    )
                pages.add_unread(len(pdf), page_kinds)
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


def _render(pdf: Any, number: int) -> Any:
    page = pdf[number - 1]
    return page.render(scale=INK_SIDE / max(page.get_width(), page.get_height(), 1.0)).to_pil()


def _valid_crop_bounds(page: int, bbox: NormalizedBbox, max_width: int) -> bool:
    x0, y0, x1, y1 = bbox
    return (
        1 <= page <= MAX_PAGES
        and MIN_CROP_WIDTH <= max_width <= MAX_CROP_WIDTH
        and all(math.isfinite(val) for val in bbox)
        and 0.0 <= x0 < x1 <= 1.0
        and 0.0 <= y0 < y1 <= 1.0
    )


def _crop_and_encode(image: Any, bbox: NormalizedBbox, max_width: int, image_mod: Any) -> dict[str, object]:
    width, height = image.size
    if width <= 0 or height <= 0:
        raise Refusal("unreadable")
    x0, y0, x1, y1 = bbox
    left = max(0, min(width - 1, math.floor(x0 * width)))
    top = max(0, min(height - 1, math.floor(y0 * height)))
    right = max(left + 1, min(width, math.ceil(x1 * width)))
    bottom = max(top + 1, min(height, math.ceil(y1 * height)))
    cropped = image.crop((left, top, right, bottom))
    try:
        scale = min(1.0, max_width / cropped.width, MAX_CROP_HEIGHT / cropped.height)
        if scale < 1.0:
            new_w = max(1, round(cropped.width * scale))
            new_h = max(1, round(cropped.height * scale))
            resized = cropped.resize((new_w, new_h), image_mod.Resampling.LANCZOS)
            cropped.close()
            cropped = resized
        buf = io.BytesIO()
        cropped.save(buf, format="PNG")
        png = buf.getvalue()
        if len(png) > MAX_CROP_PNG_BYTES:
            raise Refusal("too_large")
        return {
            "png_base64": base64.b64encode(png).decode("ascii"),
            "width": int(cropped.width),
            "height": int(cropped.height),
            "sha256": hashlib.sha256(png).hexdigest(),
        }
    finally:
        cropped.close()


def _render_pdf_crop(
    data: bytes,
    page_number: int,
    bbox: NormalizedBbox,
    max_width: int,
    image_mod: Any,
) -> dict[str, object]:
    try:
        import pypdfium2  # noqa: PLC0415 - direct dependency of optional docling extra
    except ImportError:
        raise Refusal("unsupported_format") from None
    try:
        pdf = pypdfium2.PdfDocument(data)
    except pypdfium2.PdfiumError as error:
        raise Refusal("password_protected" if error.err_code in LOCKED else "unreadable") from None
    with pdf:
        if page_number > len(pdf):
            raise Refusal("unreadable")
        try:
            page = pdf[page_number - 1]
            pw, ph = float(page.get_width()), float(page.get_height())
            if math.isfinite(pw) and math.isfinite(ph) and pw > 0.0 and ph > 0.0:
                scale = min(CROP_DPI / 72.0, math.sqrt(MAX_IMAGE_PIXELS / (pw * ph)))
                bitmap = page.render(scale=scale)
                try:
                    rendered = bitmap.to_pil()
                    try:
                        return _crop_and_encode(rendered, bbox, max_width, image_mod)
                    finally:
                        rendered.close()
                finally:
                    close_bitmap = getattr(bitmap, "close", None)
                    if callable(close_bitmap):
                        close_bitmap()
        except Refusal:
            raise
        except (pypdfium2.PdfiumError, OSError, ValueError):
            raise Refusal("unreadable") from None
    raise Refusal("unreadable")


def _render_image_crop(
    data: bytes,
    page_number: int,
    bbox: NormalizedBbox,
    max_width: int,
    image_mod: Any,
) -> dict[str, object]:
    if not _image_fits_pixel_budget(data):
        raise Refusal("unreadable")
    try:
        with image_mod.open(io.BytesIO(data)) as image:
            frame_count = max(int(getattr(image, "n_frames", 1)), 1)
            if page_number <= frame_count:
                if page_number > 1:
                    image.seek(page_number - 1)
                return _crop_and_encode(image, bbox, max_width, image_mod)
    except Refusal:
        raise
    except (
        image_mod.DecompressionBombError,
        image_mod.UnidentifiedImageError,
        OSError,
        EOFError,
        ValueError,
    ):
        raise Refusal("unreadable") from None
    raise Refusal("unreadable")


def render_crop(
    path: str,
    page: int,
    bbox: NormalizedBbox,
    max_width: int = DEFAULT_CROP_WIDTH,
) -> dict[str, object]:
    """Renders a PNG crop for `.pdf` or `IMAGE_SUFFIXES` (width `64..=1600`, PNG `<= 2 MiB`).

    Raises `Refusal("unsupported_format" | "password_protected" | "too_large" | "unreadable")`.
    """
    if not _valid_crop_bounds(page, bbox, max_width):
        raise Refusal("unreadable")
    suffix = PurePath(path).suffix.lower()
    if suffix != ".pdf" and suffix not in IMAGE_SUFFIXES:
        raise Refusal("unsupported_format")
    try:
        image_mod = _apply_image_pixel_cap()
    except ImportError:
        raise Refusal("unsupported_format") from None
    data = read_bounded(path)
    if suffix == ".pdf":
        return _render_pdf_crop(data, page, bbox, max_width, image_mod)
    return _render_image_crop(data, page, bbox, max_width, image_mod)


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

    def __init__(self, *, manifest_sha256: str | None = None) -> None:
        self._builder = PageBuilder()
        self._scores: dict[int, float] = {}
        self._margins: list[str] = []
        self._manifest_sha256 = manifest_sha256
        self._next = 1

    def add(
        self,
        result: Any,
        last: int,
        *,
        read: set[int] | None,
        page_kinds: dict[int, PageKind],
        blank: Callable[[int], bool],
    ) -> None:
        """Adds the pages up to `last`. `read` names those Docling got through; None means all."""
        self._scores |= _ocr_scores(result)
        self._margins.extend(_margin_texts(result))
        words = False

        def end_page() -> None:
            nonlocal words
            number = self._next
            done = read is None or number in read
            ocr_used = number in self._scores
            # No words on a page that is not blank: a photo, a drawing or a scan nobody can read.
            self._builder.end_page(
                readable=done and (words or blank(number)),
                scanned=ocr_used,
                ocr_used=ocr_used,
                ocr_confidence=ocr.single_confidence_percent(self._scores.get(number)),
                page_kind=page_kinds.get(number, "native"),
            )
            self._next, words = number + 1, False

        for item, _depth in () if result is None else result.document.iterate_items(traverse_pictures=True):
            provenance = getattr(item, "prov", None)
            number = int(provenance[0].page_no) if provenance else self._next
            while self._next < min(number, last):
                end_page()
            bbox = _normalized_bbox(item, result.document, number)
            page_conf = ocr.single_confidence_percent(self._scores.get(number))
            words = _add_item(self._builder, item, result.document, bbox=bbox, confidence=page_conf) or words
        while self._next <= last:
            end_page()

    def add_unread(self, last: int, page_kinds: dict[int, PageKind]) -> None:
        """Counts the pages up to `last` that no part reached as unreadable."""
        while self._next <= last:
            self._builder.end_page(readable=False, page_kind=page_kinds.get(self._next, "native"))
            self._next += 1

    def document(self) -> Document:
        built_pages = self._builder.pages()
        readable_ocr_pages = [page for page in built_pages if page.text is not None and page.ocr_used]
        pages_ocr = len(readable_ocr_pages)
        readable_scores = [
            self._scores[page.number] for page in readable_ocr_pages if page.number in self._scores
        ]
        mean_conf = ocr.confidence_percent(readable_scores)
        min_conf = ocr.min_confidence_percent(readable_scores)
        provenance = OcrProvenance(
            engine="rapidocr-onnxruntime" if pages_ocr > 0 else "docling",
            model_manifest_sha256=self._manifest_sha256,
            languages=("iso:fr",) if pages_ocr > 0 else (),
            pages_ocr=pages_ocr,
            mean_confidence=mean_conf,
            min_confidence=min_conf,
        )
        return Document(
            built_pages,
            ocr_confidence=mean_conf,
            margins=margin_lines(self._margins),
            ocr_provenance=provenance,
        )


def _is_finite_number(value: object) -> TypeGuard[int | float]:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return False
    try:
        return math.isfinite(float(value))
    except OverflowError:
        return False


def _normalized_bbox(item: Any, document: Any, page_no: int) -> NormalizedBbox | None:
    provenance = getattr(item, "prov", None)
    if not provenance:
        return None
    raw_bbox = getattr(provenance[0], "bbox", None)
    pages_map = getattr(document, "pages", None) or {}
    page_info = pages_map.get(page_no)
    size = getattr(page_info, "size", None)
    if raw_bbox is None or size is None:
        return None
    raw_w = getattr(size, "width", None)
    raw_h = getattr(size, "height", None)
    if not (_is_finite_number(raw_w) and _is_finite_number(raw_h)):
        return None
    page_w, page_h = float(raw_w), float(raw_h)
    if page_w <= 0.0 or page_h <= 0.0:
        return None
    raw_l = getattr(raw_bbox, "l", None)
    raw_t = getattr(raw_bbox, "t", None)
    raw_r = getattr(raw_bbox, "r", None)
    raw_b = getattr(raw_bbox, "b", None)
    if not (
        _is_finite_number(raw_l)
        and _is_finite_number(raw_t)
        and _is_finite_number(raw_r)
        and _is_finite_number(raw_b)
    ):
        return None
    left, top, right, bottom = float(raw_l), float(raw_t), float(raw_r), float(raw_b)
    origin = str(getattr(raw_bbox, "coord_origin", "")).upper()
    if "BOTTOMLEFT" in origin:
        y0_raw = page_h - max(top, bottom)
        y1_raw = page_h - min(top, bottom)
    else:
        y0_raw = min(top, bottom)
        y1_raw = max(top, bottom)
    x0 = round(max(0.0, min(1.0, min(left, right) / page_w)), 4)
    y0 = round(max(0.0, min(1.0, y0_raw / page_h)), 4)
    x1 = round(max(0.0, min(1.0, max(left, right) / page_w)), 4)
    y1 = round(max(0.0, min(1.0, y1_raw / page_h)), 4)
    return (x0, y0, x1, y1) if x0 < x1 and y0 < y1 else None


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


def _add_item(
    builder: PageBuilder,
    item: Any,
    document: Any,
    *,
    bbox: NormalizedBbox | None = None,
    confidence: int | None = None,
) -> bool:
    """Adds the words of `item`, and says whether it had any."""
    doc = _item_types()
    kind: BlockKind = "paragraph"
    if isinstance(item, doc.TableItem):
        text = str(item.export_to_markdown(doc=document))
        kind = "table"
    elif isinstance(item, doc.ListItem) and item.enumerated:
        # Docling takes the number off the text, and a tender's clause is known by its number.
        text = f"{item.marker} {item.text}"
        kind = "list_item"
    elif isinstance(item, doc.TextItem):
        text = str(item.text)
    else:
        return False
    if isinstance(item, doc.TitleItem):
        builder.heading(0, text, text, meta=BlockMeta(kind="title", bbox=bbox, confidence=confidence))
    elif isinstance(item, doc.SectionHeaderItem):
        builder.heading(
            int(item.level), text, text, meta=BlockMeta(kind="heading", bbox=bbox, confidence=confidence)
        )
    else:
        builder.body(text, meta=BlockMeta(kind=kind, bbox=bbox, confidence=confidence))
    return bool(text.strip())
