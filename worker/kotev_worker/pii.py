"""Finds personal data in an excerpt and redacts it, before a Mode B send (C-13).

`RuleBasedDetector` finds only obvious identifiers. Presidio is the detector the specification
names; `presidio_detector` is its seam and supports English (`en`) and French (`fr`).
"""

from __future__ import annotations

import importlib.metadata
import importlib.util
import re
from collections.abc import Callable
from dataclasses import dataclass
from typing import Any, Final, Protocol

# Each pattern either has bounded quantifiers or cannot fail once started, so a hostile excerpt
# costs linear time.
_EMAIL: Final = re.compile(r"[\w.%+-]{1,64}@[\w-]{1,63}(?:\.[\w-]{1,63}){1,8}")
_INTERNATIONAL_PHONE: Final = re.compile(r"(?<![\w+])\+\d[\d ()./-]{6,22}\d(?!\w)")
_DIGIT_RUN: Final = re.compile(r"\d[\d -]*")
_PHONE_DIGITS: Final = range(8, 16)  # E.164 allows at most 15 digits
_ID_MIN_DIGITS: Final = 9
_SPACY_MODELS: Final = {"en": "en_core_web_sm", "fr": "fr_core_news_sm"}


@dataclass(frozen=True)
class Span:
    start: int
    end: int
    kind: str


class Detector(Protocol):
    def detect(self, text: str) -> list[Span]: ...


class RuleBasedDetector:
    """Finds e-mail addresses, international phone numbers and runs of nine or more digits.

    This is NOT a substitute for Presidio. It finds no names, postal addresses, national phone
    numbers written without a country code, or identifiers that mix letters and digits (most
    IBANs, passport numbers). It exists so the redaction path runs and is tested without
    Presidio's spaCy model. A Mode B send must use Presidio, or a person must review the preview.
    """

    def detect(self, text: str) -> list[Span]:
        spans = [Span(m.start(), m.end(), "email") for m in _EMAIL.finditer(text)]
        spans += [
            Span(m.start(), m.end(), "phone")
            for m in _INTERNATIONAL_PHONE.finditer(text)
            if sum(c.isdigit() for c in m.group()) in _PHONE_DIGITS
        ]
        for match in _DIGIT_RUN.finditer(text):
            run = match.group().rstrip(" -")
            end = match.start() + len(run)
            inside_word = _is_word_char(text, match.start() - 1) or _is_word_char(text, end)
            if not inside_word and sum(c.isdigit() for c in run) >= _ID_MIN_DIGITS:
                spans.append(Span(match.start(), end, "number"))
        return spans


def _is_word_char(text: str, index: int) -> bool:
    return 0 <= index < len(text) and (text[index].isalnum() or text[index] == "_")


@dataclass(frozen=True)
class Redaction:
    text: str
    count: int


def redact(text: str, detector: Detector) -> Redaction:
    """Replaces each detected span, overlapping spans merged, with its kind in brackets."""
    merged: list[Span] = []
    for span in sorted(detector.detect(text), key=lambda s: (s.start, -s.end)):
        if merged and span.start < merged[-1].end:
            last = merged[-1]
            merged[-1] = Span(last.start, max(last.end, span.end), last.kind)
        else:
            merged.append(span)
    pieces: list[str] = []
    cursor = 0
    for span in merged:
        pieces += [text[cursor : span.start], f"[{span.kind.upper()}]"]
        cursor = span.end
    pieces.append(text[cursor:])
    return Redaction("".join(pieces), len(merged))


class _PresidioCache:
    def __init__(self) -> None:
        self._detectors: dict[str, Detector] = {}

    def __call__(self, language: str = "en") -> Detector | None:
        lang = language.lower()
        if lang not in _SPACY_MODELS:
            return None
        cached = self._detectors.get(lang)
        if cached is not None:
            return cached
        # Presidio downloads a model that is not installed. The worker downloads nothing, so it does not ask.
        if importlib.util.find_spec("presidio_analyzer") is None or not _is_installed(_SPACY_MODELS[lang]):
            return None
        try:
            from presidio_analyzer import AnalyzerEngine  # noqa: PLC0415 - optional, heavy import

            engine = _build_presidio_engine(AnalyzerEngine, lang)
        except (OSError, ImportError):
            return None
        detector: Detector = _PresidioDetector(lambda text: engine.analyze(text=text, language=lang))
        self._detectors[lang] = detector
        return detector

    def cache_clear(self) -> None:
        self._detectors.clear()


def _is_installed(package: str) -> bool:
    try:
        importlib.metadata.distribution(package)
    except importlib.metadata.PackageNotFoundError:
        return False
    return True


def _build_presidio_engine(analyzer_cls: Any, language: str) -> Any:
    from presidio_analyzer.nlp_engine import NlpEngineProvider  # noqa: PLC0415

    provider = NlpEngineProvider(
        nlp_configuration={
            "nlp_engine_name": "spacy",
            "models": [{"lang_code": language, "model_name": _SPACY_MODELS[language]}],
        }
    )
    return analyzer_cls(nlp_engine=provider.create_engine(), supported_languages=[language])


presidio_detector = _PresidioCache()


class _PresidioDetector:
    def __init__(self, analyze: Callable[[str], list[Any]]) -> None:
        self._analyze = analyze

    def detect(self, text: str) -> list[Span]:
        return [Span(int(r.start), int(r.end), str(r.entity_type).lower()) for r in self._analyze(text)]
