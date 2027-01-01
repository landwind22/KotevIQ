"""Lightweight scan and garbled-text triage for PDF pages before Docling OCR."""

from __future__ import annotations

import re
import unicodedata
from dataclasses import dataclass
from typing import Any, Final, Literal

TriageKind = Literal["native", "scan", "garbled_text"]

STAMP_CHARS: Final = 200
SCAN_COVER: Final = 0.5
GARBLE_MIN_CHARS: Final = 20
GARBLE_THRESHOLD: Final = 0.15
NO_INK_MODES: Final = frozenset({3, 7})  # PDF text rendering modes: invisible, and clip only

_CID_RE: Final = re.compile(r"\(cid:\d+\)|/cid:\d+")
_GARBLE_CATEGORIES: Final = frozenset({"Cc", "Cs", "Co"})


@dataclass(frozen=True)
class TriageDecision:
    kind: TriageKind
    needs_full_page_ocr: bool
    text_chars: int
    image_cover: float
    garble_ratio: float


def classify_page_metrics(*, text: str, image_cover: float) -> TriageDecision:
    """Classifies a PDF page from extracted visible text and largest image coverage fraction.

    Each CID placeholder token (`(cid:N)` or `/cid:N`) counts as one glyph rather than its syntax
    length so a single unmapped glyph on a normal line does not trigger full-page OCR.
    """
    cid_glyphs = 0

    def _strip_cid(_match: re.Match[str]) -> str:
        nonlocal cid_glyphs
        cid_glyphs += 1
        return ""

    remainder = _CID_RE.sub(_strip_cid, text)
    plain_chars = 0
    bad_chars = cid_glyphs
    for ch in remainder:
        if ch.isspace():
            continue
        plain_chars += 1
        if ch == "\ufffd" or unicodedata.category(ch) in _GARBLE_CATEGORIES:
            bad_chars += 1
    text_chars = cid_glyphs + plain_chars
    garble_ratio = min(1.0, bad_chars / text_chars) if text_chars > 0 else 0.0
    cover = max(0.0, image_cover)
    if text_chars == 0 or (text_chars <= STAMP_CHARS and cover >= SCAN_COVER):
        return TriageDecision("scan", True, text_chars, cover, garble_ratio)
    if text_chars >= GARBLE_MIN_CHARS and garble_ratio >= GARBLE_THRESHOLD:
        return TriageDecision("garbled_text", True, text_chars, cover, garble_ratio)
    return TriageDecision("native", False, text_chars, cover, garble_ratio)


def triage_pdf_page(page: Any) -> TriageDecision:
    from pypdfium2 import raw  # noqa: PLC0415 - direct dependency of optional docling extra

    area = max(float(page.get_width()) * float(page.get_height()), 1.0)
    cover = 0.0
    parts: list[str] = []
    kinds = (raw.FPDF_PAGEOBJ_TEXT, raw.FPDF_PAGEOBJ_IMAGE)
    for item in page.get_objects(filter=kinds, textpage=page.get_textpage()):
        if item.type == raw.FPDF_PAGEOBJ_IMAGE:
            left, bottom, right, top = item.get_bounds()
            cover = max(cover, (right - left) * (top - bottom) / area)
        elif raw.FPDFTextObj_GetTextRenderMode(item) not in NO_INK_MODES:
            extracted = item.extract()
            if extracted:
                parts.append(extracted)
    return classify_page_metrics(text="".join(parts), image_cover=cover)
