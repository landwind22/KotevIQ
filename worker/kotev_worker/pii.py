"""Finds personal data in an excerpt and redacts it, before a Mode B send (C-13).

`RuleBasedDetector` finds only obvious identifiers. Presidio is the detector the specification
names; `presidio_detector` is its seam and supports English (`en`) and French (`fr`).
"""

from __future__ import annotations

import importlib.metadata
import importlib.util
import re
from collections.abc import Callable, Sequence
from dataclasses import dataclass
from typing import Any, Final, Protocol

# Each pattern either has bounded quantifiers or cannot fail once started, so a hostile excerpt
# costs linear time.
_EMAIL: Final = re.compile(r"[\w.%+-]{1,64}@[\w-]{1,63}(?:\.[\w-]{1,63}){1,8}")
_INTERNATIONAL_PHONE: Final = re.compile(r"(?<![\w+])\+\d[\d ()./-]{6,22}\d(?!\w)")
_FR_PHONE: Final = re.compile(r"(?<!\w)0[1-9](?:[ .-]?\d{2}){4}(?!\w)")
_OCTET: Final = r"(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)"
_IPV4: Final = re.compile(rf"(?<!\d\.)(?<!\w){_OCTET}(?:\.{_OCTET}){{3}}(?!(?:\.\d|\w))")
_US_SSN: Final = re.compile(r"(?<![\w-])(\d{3})-(\d{2})-(\d{4})(?![\w-])")
_FR_NIR: Final = re.compile(
    r"(?<!\w)([12])[ -]?(\d{2})[ -]?(0[1-9]|1[0-2]|[2-9]\d)[ -]?"
    r"(\d{2}|2[ABab])[ -]?(\d{3})[ -]?(\d{3})[ -]?(\d{2})(?!\w)"
)
_IBAN_START: Final = re.compile(r"(?<![A-Za-z0-9])[A-Za-z]{2}[0-9]{2}")
_IBAN_CANDIDATE: Final = re.compile(r"[A-Za-z]{2}[0-9]{2}(?:[ \u00a0-]?[A-Za-z0-9]){11,30}")
_CARD_CANDIDATE: Final = re.compile(r"(?<![A-Za-z0-9_])[1-9][0-9]{3}(?:[ \u00a0-]?[0-9]){9,15}")
_DIGIT_RUN: Final = re.compile(r"\d[\d \u00a0-]*")
_SEP_STRIP: Final = str.maketrans("", "", " \u00a0-")
_IBAN_TRANS: Final = str.maketrans(
    {chr(c): str(c - ord("A") + 10) for c in range(ord("A"), ord("Z") + 1)}
    | {chr(c): str(c - ord("a") + 10) for c in range(ord("a"), ord("z") + 1)}
)
_PHONE_DIGITS: Final = range(8, 16)  # E.164 allows at most 15 digits
_ID_MIN_DIGITS: Final = 9
_IBAN_MIN_LEN: Final = 15
_IBAN_MAX_LEN: Final = 34
_CARD_MIN_LEN: Final = 13
_CARD_MAX_LEN: Final = 19
_LUHN_ADJUST: Final = 9
_NIR_MODULUS: Final = 97
_SSN_EXCLUDED_AREA: Final = 666
_SSN_RESERVED_AREA_MIN: Final = 900
_SPACY_MODELS: Final = {"en": "en_core_web_sm", "fr": "fr_core_news_sm"}


@dataclass(frozen=True)
class Span:
    start: int
    end: int
    kind: str


class Detector(Protocol):
    def detect(self, text: str) -> list[Span]: ...


class RuleBasedDetector:
    """Finds e-mail addresses, phones, IPv4, checksum-validated IBAN/card/NIR/SSN, and long digit runs.

    This is NOT a substitute for Presidio. It finds no names, postal addresses, or identifiers
    without a pattern or checksum rule (such as passport numbers). It exists so the redaction
    path runs offline and augments Presidio with deterministic checksum validators. A Mode B send
    must use Presidio, or a person must review the preview.
    """

    def detect(self, text: str) -> list[Span]:
        text = text.replace("\u00a0", " ").replace("\u202f", " ")
        spans = [Span(m.start(), m.end(), "email") for m in _EMAIL.finditer(text)]
        spans += [Span(m.start(), m.end(), "ip_address") for m in _IPV4.finditer(text)]
        spans += [Span(m.start(), m.end(), "phone") for m in _FR_PHONE.finditer(text)]
        spans += [
            Span(m.start(), m.end(), "phone")
            for m in _INTERNATIONAL_PHONE.finditer(text)
            if sum(c.isdigit() for c in m.group()) in _PHONE_DIGITS
        ]
        spans += _find_validated(text)
        spans += _find_digit_runs(text)
        return spans


class CompositeDetector:
    def __init__(self, detectors: Sequence[Detector]) -> None:
        self._detectors = tuple(detectors)

    def detect(self, text: str) -> list[Span]:
        spans: list[Span] = []
        for detector in self._detectors:
            spans.extend(detector.detect(text))
        return spans


def _is_ascii_alnum(ch: str) -> bool:
    return ch.isascii() and ch.isalnum()


def _find_validated(text: str) -> list[Span]:
    spans = _find_ibans(text)
    spans += _find_cards(text)
    spans += [Span(m.start(), m.end(), "fr_nir") for m in _FR_NIR.finditer(text) if _valid_fr_nir(m)]
    spans += [Span(m.start(), m.end(), "us_ssn") for m in _US_SSN.finditer(text) if _valid_us_ssn(m)]
    return spans


def _find_ibans(text: str) -> list[Span]:
    spans: list[Span] = []
    next_start = 0
    for match in _IBAN_START.finditer(text):
        start = match.start()
        if start < next_start:
            continue
        cand = _IBAN_CANDIDATE.match(text, start)
        if cand is None:
            continue
        end = _shrink_valid(text, start, cand.end(), _IBAN_MIN_LEN, _valid_iban)
        if end is not None:
            spans.append(Span(start, end, "iban"))
            next_start = end
    return spans


def _find_cards(text: str) -> list[Span]:
    spans: list[Span] = []
    pos = 0
    while (match := _CARD_CANDIDATE.search(text, pos)) is not None:
        start = match.start()
        end = _shrink_valid(text, start, match.end(), _CARD_MIN_LEN, _valid_luhn)
        if end is not None:
            spans.append(Span(start, end, "credit_card"))
            pos = end
        else:
            sep = _first_sep(text, start, match.end())
            pos = sep + 1 if sep >= 0 else match.end()
    return spans


def _first_sep(text: str, start: int, end: int) -> int:
    indices = [idx for sep in (" ", "\u00a0", "-") if (idx := text.find(sep, start, end)) >= 0]
    return min(indices) if indices else -1


def _last_sep(text: str, start: int, end: int) -> int:
    return max(text.rfind(" ", start, end), text.rfind("\u00a0", start, end), text.rfind("-", start, end))


def _shrink_valid(
    text: str, start: int, end: int, min_len: int, validator: Callable[[str], bool]
) -> int | None:
    if end < len(text) and _is_ascii_alnum(text[end]):
        end = _last_sep(text, start, end)
        if end < 0:
            return None
    while end - start >= min_len:
        if validator(text[start:end]):
            return end
        sep = _last_sep(text, start, end)
        if sep < 0:
            break
        end = sep
    return None


def _find_digit_runs(text: str) -> list[Span]:
    spans: list[Span] = []
    for match in _DIGIT_RUN.finditer(text):
        run = match.group().rstrip(" \u00a0-")
        start = match.start()
        end = start + len(run)
        while start < end and _is_word_char(text, start - 1):
            sep = _first_sep(text, start, end)
            if sep < 0:
                break
            start = sep + 1
            while start < end and text[start] in " \u00a0-":
                start += 1
        while start < end and _is_word_char(text, end):
            sep = _last_sep(text, start, end)
            if sep < 0:
                break
            end = start + len(text[start:sep].rstrip(" \u00a0-"))
        inside_word = _is_word_char(text, start - 1) or _is_word_char(text, end)
        if not inside_word and sum(c.isdigit() for c in text[start:end]) >= _ID_MIN_DIGITS:
            spans.append(Span(start, end, "number"))
    return spans


def _valid_iban(raw: str) -> bool:
    if not (raw.isupper() or raw.islower()):
        return False
    cleaned = raw.translate(_SEP_STRIP)
    if not cleaned.isascii() or not _IBAN_MIN_LEN <= len(cleaned) <= _IBAN_MAX_LEN or not cleaned.isalnum():
        return False
    return int((cleaned[4:] + cleaned[:4]).translate(_IBAN_TRANS)) % 97 == 1


def _valid_luhn(raw: str) -> bool:
    cleaned = raw.translate(_SEP_STRIP)
    if not cleaned.isascii() or not cleaned.isdigit() or not _CARD_MIN_LEN <= len(cleaned) <= _CARD_MAX_LEN:
        return False
    zero = ord("0")
    total = 0
    for idx, ch in enumerate(reversed(cleaned)):
        contribution = ord(ch) - zero
        if idx % 2 == 1:
            doubled = contribution * 2
            contribution = doubled - _LUHN_ADJUST if doubled > _LUHN_ADJUST else doubled
        total += contribution
    return total % 10 == 0


def _valid_fr_nir(match: re.Match[str]) -> bool:
    sex, year, month, dept, commune, order, key_str = match.groups()
    dept_norm = {"2A": "19", "2B": "18"}.get(dept.upper(), dept)
    base = int(f"{sex}{year}{month}{dept_norm}{commune}{order}")
    key = int(key_str)
    return 1 <= key <= _NIR_MODULUS and (_NIR_MODULUS - (base % _NIR_MODULUS)) == key


def _valid_us_ssn(match: re.Match[str]) -> bool:
    area, group, serial = (int(part) for part in match.groups())
    area_ok = area not in {0, _SSN_EXCLUDED_AREA} and area < _SSN_RESERVED_AREA_MIN
    return area_ok and group != 0 and serial != 0


def _is_word_char(text: str, index: int) -> bool:
    return 0 <= index < len(text) and (text[index].isalnum() or text[index] == "_")


@dataclass(frozen=True)
class Redaction:
    text: str
    count: int


def redact(text: str, detector: Detector) -> Redaction:
    """Replaces each detected span, overlapping spans merged, preferring specific kinds over `number`."""
    merged: list[Span] = []
    for span in sorted(detector.detect(text), key=lambda s: (s.start, -s.end, s.kind == "number")):
        if merged and span.start < merged[-1].end:
            last = merged[-1]
            kind = span.kind if last.kind == "number" and span.kind != "number" else last.kind
            merged[-1] = Span(last.start, max(last.end, span.end), kind)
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
