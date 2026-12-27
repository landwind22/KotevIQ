"""OCR seam for scanned pages.

Docling runs the OCR engine itself. This module only finds whether it is installed and turns
per-page scores into the percentage the pre-flight report carries (FR-80).
"""

from __future__ import annotations

import importlib.util
import math
from collections.abc import Iterable


def available() -> bool:
    return all(importlib.util.find_spec(name) is not None for name in ("rapidocr", "onnxruntime"))


def confidence_percent(scores: Iterable[float]) -> int | None:
    """The mean of per-page scores in [0, 1], as a whole percent.

    Docling reports NaN for a page OCR did not touch; such scores, and any outside [0, 1], are
    left out. Returns None when no page has a usable score.
    """
    usable = [score for score in scores if not math.isnan(score) and 0.0 <= score <= 1.0]
    if not usable:
        return None
    return round(100 * sum(usable) / len(usable))
