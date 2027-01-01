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


def _usable_scores(scores: Iterable[float]) -> list[float]:
    return [score for score in scores if not math.isnan(score) and 0.0 <= score <= 1.0]


def single_confidence_percent(score: float | None) -> int | None:
    """Turns one score in [0, 1] into a whole percent, or None when absent or out of range."""
    if score is None or math.isnan(score) or not 0.0 <= score <= 1.0:
        return None
    return round(100 * score)


def confidence_percent(scores: Iterable[float]) -> int | None:
    """The mean of per-page scores in [0, 1], as a whole percent.

    Docling reports NaN for a page OCR did not touch; such scores, and any outside [0, 1], are
    left out. Returns None when no page has a usable score.
    """
    usable = _usable_scores(scores)
    if not usable:
        return None
    return round(100 * sum(usable) / len(usable))


def min_confidence_percent(scores: Iterable[float]) -> int | None:
    """The lowest usable per-page score in [0, 1], as a whole percent, or None when empty."""
    usable = _usable_scores(scores)
    if not usable:
        return None
    return round(100 * min(usable))
