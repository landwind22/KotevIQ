"""Docling backend for PDF, PowerPoint, Excel, HTML and images.

UNVERIFIED: Docling is an optional dependency (`uv sync --extra docling`) that pulls in torch. It
is not installed in the development environment, so no test has run this module. The calls follow
the Docling 2.x API; check them against the pinned version before this backend ships.

The built-in backend keeps plain text, Markdown and .docx, so a Docling install changes only the
formats the built-in backend cannot read.
"""

from __future__ import annotations

import importlib.util
import io
import logging
import math
from typing import Any, Final

from kotev_worker import ocr
from kotev_worker.parse import Document, PageBuilder

SUFFIXES: Final = frozenset(
    {".pdf", ".pptx", ".xlsx", ".html", ".htm", ".png", ".jpg", ".jpeg", ".tif", ".tiff"}
)


def available() -> tuple[DoclingBackend, ...]:
    return (DoclingBackend(),) if importlib.util.find_spec("docling") is not None else ()


class DoclingBackend:  # pragma: no cover - unverified, see the module docstring
    def __init__(self) -> None:
        # Docling's own log lines can quote document text; stderr must not carry any.
        logging.getLogger("docling").setLevel(logging.CRITICAL)

    @property
    def suffixes(self) -> frozenset[str]:
        return SUFFIXES

    def read(self, data: bytes, suffix: str) -> Document:
        result = _convert(data, suffix)
        if result is None:
            # A PDF with an /Encrypt entry that Docling cannot open needs a password to read.
            locked = suffix == ".pdf" and b"/Encrypt" in data
            return Document.locked() if locked else Document.unreadable()
        scores = _ocr_scores(result)
        builder = PageBuilder()
        page_count = max(len(result.document.pages), 1)
        current = 1
        for item, _depth in result.document.iterate_items():
            provenance = getattr(item, "prov", None)
            page_no = int(provenance[0].page_no) if provenance else current
            while current < min(page_no, page_count):
                builder.end_page(scanned=current in scores, ocr_used=current in scores)
                current += 1
            _add_item(builder, item, result.document)
        while current <= page_count:
            builder.end_page(scanned=current in scores, ocr_used=current in scores)
            current += 1
        return Document(builder.pages(), ocr_confidence=ocr.confidence_percent(scores.values()))


def _convert(data: bytes, suffix: str) -> Any:  # pragma: no cover - unverified
    from docling.datamodel.base_models import (  # noqa: PLC0415 - optional, heavy import
        ConversionStatus,
        DocumentStream,
        InputFormat,
    )
    from docling.datamodel.pipeline_options import (  # noqa: PLC0415
        PdfPipelineOptions,
        RapidOcrOptions,
        TesseractCliOcrOptions,
    )
    from docling.document_converter import DocumentConverter, PdfFormatOption  # noqa: PLC0415

    options = PdfPipelineOptions()
    engine = ocr.available_engine()
    options.do_ocr = engine is not None
    if engine == "rapidocr":
        options.ocr_options = RapidOcrOptions()
    elif engine == "tesseract":
        options.ocr_options = TesseractCliOcrOptions()
    converter = DocumentConverter(format_options={InputFormat.PDF: PdfFormatOption(pipeline_options=options)})
    # A fixed name: the user's file name never reaches Docling or its logs.
    source = DocumentStream(name=f"document{suffix}", stream=io.BytesIO(data))
    result = converter.convert(source, raises_on_error=False)
    succeeded = (ConversionStatus.SUCCESS, ConversionStatus.PARTIAL_SUCCESS)
    return result if result.status in succeeded else None


def _ocr_scores(result: Any) -> dict[int, float]:  # pragma: no cover - unverified
    """Per-page OCR scores. Docling reports NaN for a page OCR did not touch."""
    pages = getattr(getattr(result, "confidence", None), "pages", None) or {}
    scores = {int(number): float(getattr(page, "ocr_score", math.nan)) for number, page in pages.items()}
    return {number: score for number, score in scores.items() if not math.isnan(score)}


def _add_item(builder: PageBuilder, item: Any, document: Any) -> None:  # pragma: no cover - unverified
    from docling_core.types.doc import (  # noqa: PLC0415
        SectionHeaderItem,
        TableItem,
        TextItem,
        TitleItem,
    )

    if isinstance(item, TitleItem):
        builder.heading(0, str(item.text), str(item.text))
    elif isinstance(item, SectionHeaderItem):
        builder.heading(int(item.level), str(item.text), str(item.text))
    elif isinstance(item, TextItem):
        builder.body(str(item.text))
    elif isinstance(item, TableItem):
        builder.body(str(item.export_to_markdown(doc=document)))
