"""OCR seam for scanned pages.

Docling runs the OCR engine itself. This module only finds which engine is installed and turns
per-page scores into the percentage the pre-flight report carries (FR-80).

UNVERIFIED: neither RapidOCR (`uv sync --extra ocr`) nor Tesseract is installed in the development
environment, so no OCR engine has run against this code.
"""

from __future__ import annotations

import importlib.util
import math
import shutil
from collections.abc import Iterable
from typing import Literal

Engine = Literal["rapidocr", "tesseract"]


def available_engine() -> Engine | None:
    """RapidOCR first: it ships as a wheel. Tesseract needs its own binary on PATH."""
    if importlib.util.find_spec("rapidocr") is not None:
        return "rapidocr"
    if shutil.which("tesseract") is not None:
        return "tesseract"
    return None


def confidence_percent(scores: Iterable[float]) -> int | None:
    """The mean of per-page scores in [0, 1], as a whole percent.

    Docling reports NaN for a page OCR did not touch; such scores, and any outside [0, 1], are
    left out. Returns None when no page has a usable score.
    """
    usable = [score for score in scores if not math.isnan(score) and 0.0 <= score <= 1.0]
    if not usable:
        return None
    return round(100 * sum(usable) / len(usable))
