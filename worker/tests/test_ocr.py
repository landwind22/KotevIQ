"""The OCR seam: engine choice and the confidence figure the pre-flight report carries (FR-80)."""

from __future__ import annotations

import importlib.util
import math
import shutil

import pytest

from kotev_worker import ocr


@pytest.mark.parametrize(
    ("scores", "percent"),
    [([0.9, 0.8], 85), ([0.9, math.nan], 90), ([1.5, -0.1, 0.5], 50), ([], None), ([math.nan], None)],
    ids=["mean", "nan-skipped", "out-of-range-skipped", "none", "only-nan"],
)
def test_fr_80_ocr_confidence_is_a_whole_percent_of_usable_scores(
    scores: list[float], percent: int | None
) -> None:
    assert ocr.confidence_percent(scores) == percent


def test_rapidocr_is_preferred_then_tesseract_then_none(monkeypatch: pytest.MonkeyPatch) -> None:
    installed: set[str] = set()
    monkeypatch.setattr(importlib.util, "find_spec", lambda name: object() if name in installed else None)
    monkeypatch.setattr(shutil, "which", lambda name: "/usr/bin/x" if name in installed else None)
    assert ocr.available_engine() is None
    installed.add("tesseract")
    assert ocr.available_engine() == "tesseract"
    installed.add("rapidocr")
    assert ocr.available_engine() == "rapidocr"
