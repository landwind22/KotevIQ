"""The OCR seam: engine choice and the confidence figure the pre-flight report carries (FR-80)."""

from __future__ import annotations

import importlib.util
import math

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


def test_ocr_needs_the_recogniser_and_its_runtime(monkeypatch: pytest.MonkeyPatch) -> None:
    installed: set[str] = set()
    monkeypatch.setattr(importlib.util, "find_spec", lambda name: object() if name in installed else None)
    assert not ocr.available()
    installed.add("rapidocr")
    assert not ocr.available()
    installed.add("onnxruntime")
    assert ocr.available()
