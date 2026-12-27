"""The redaction path that runs before a Mode B send (C-13)."""

from __future__ import annotations

import importlib.util
import sys
import time
import types

import pytest

from kotev_worker import pii
from kotev_worker.pii import RuleBasedDetector, redact


def test_c_13_obvious_identifiers_are_redacted_and_counted() -> None:
    text = "Contact jane.doe@client-x.co.uk or +44 20 7946 0958; account 1234 5678 9012."
    result = redact(text, RuleBasedDetector())
    assert result.text == "Contact [EMAIL] or [PHONE]; account [NUMBER]."
    assert result.count == 3


def test_c_13_text_without_identifiers_is_unchanged() -> None:
    text = "Clause 4.2.1 requires delivery by 2026-12-01 at a price of 12,500 per unit."
    assert redact(text, RuleBasedDetector()) == pii.Redaction(text, 0)


def test_overlapping_detections_are_redacted_once() -> None:
    # The phone number's digits are also a long digit run.
    assert redact("+44 20 7946 0958", RuleBasedDetector()) == pii.Redaction("[PHONE]", 1)


def test_a_long_digit_run_of_any_length_is_redacted() -> None:
    assert redact("id " + "7" * 60 + " end", RuleBasedDetector()).text == "id [NUMBER] end"


def test_digits_inside_a_word_are_not_an_identifier() -> None:
    assert redact("part ABC123456789XYZ", RuleBasedDetector()).count == 0


@pytest.mark.parametrize(
    "hostile",
    ["1 " * 500_000 + "x", "a@" * 500_000, "+1" + " 2" * 400_000 + "x", "a." * 500_000 + "@b"],
    ids=["spaced-digits", "at-signs", "long-phone", "dotted"],
)
def test_a_hostile_excerpt_costs_linear_time(hostile: str) -> None:
    started = time.monotonic()
    redact(hostile, RuleBasedDetector())
    assert time.monotonic() - started < 10, "a regular expression backtracks"


def test_the_rule_based_detector_says_it_does_not_replace_presidio() -> None:
    assert "NOT a substitute for Presidio" in (RuleBasedDetector.__doc__ or "")


def test_presidio_is_absent_when_not_installed(monkeypatch: pytest.MonkeyPatch) -> None:
    pii.presidio_detector.cache_clear()
    monkeypatch.setattr(importlib.util, "find_spec", lambda name: None)
    assert pii.presidio_detector() is None
    pii.presidio_detector.cache_clear()


def test_presidio_init_failure_falls_back_cleanly(monkeypatch: pytest.MonkeyPatch) -> None:
    pii.presidio_detector.cache_clear()
    fake_mod = types.ModuleType("presidio_analyzer")
    attempts = 0

    class FakeResult:
        def __init__(self, start: int, end: int, entity_type: str) -> None:
            self.start = start
            self.end = end
            self.entity_type = entity_type

    class FlakyAnalyzer:
        def __init__(self, nlp_engine: object, supported_languages: list[str]) -> None:
            nonlocal attempts
            assert (nlp_engine, supported_languages) == ("en_core_web_sm", ["en"])
            attempts += 1
            if attempts == 1:
                raise OSError("transient missing spacy model")

        def analyze(self, text: str, language: str) -> list[FakeResult]:
            assert language == "en"
            return [FakeResult(0, 4, "PERSON")] if text.startswith("Jane") else []

    class FakeProvider:
        def __init__(self, nlp_configuration: dict[str, list[dict[str, str]]]) -> None:
            self.model = nlp_configuration["models"][0]["model_name"]

        def create_engine(self) -> str:
            return self.model

    fake_nlp = types.ModuleType("presidio_analyzer.nlp_engine")
    monkeypatch.setattr(fake_mod, "AnalyzerEngine", FlakyAnalyzer, raising=False)
    monkeypatch.setattr(fake_nlp, "NlpEngineProvider", FakeProvider, raising=False)
    monkeypatch.setattr(importlib.util, "find_spec", lambda name: object())
    monkeypatch.setitem(sys.modules, "presidio_analyzer", fake_mod)
    monkeypatch.setitem(sys.modules, "presidio_analyzer.nlp_engine", fake_nlp)
    assert pii.presidio_detector("en") is None
    assert attempts == 0, "Presidio downloads a model that is not installed, so it must not start"
    monkeypatch.setattr(pii, "_is_installed", lambda package: package == "en_core_web_sm")
    assert pii.presidio_detector("en") is None
    recovered = pii.presidio_detector("en")
    assert recovered is not None, "transient Presidio failure must not be pinned in cache"
    assert redact("Jane Smith", recovered) == pii.Redaction("[PERSON] Smith", 1)
    assert pii.presidio_detector("de") is None
    pii.presidio_detector.cache_clear()
