"""The redaction path that runs before a Mode B send (C-13)."""

from __future__ import annotations

import importlib.util
import sys
import time
import types

import pytest

from kotev_worker import docling_backend, pii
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


def _make_iban(country: str, bban: str) -> str:
    rearranged = f"{bban}{country}00"
    digits = "".join(ch if ch.isdigit() else str(ord(ch) - ord("A") + 10) for ch in rearranged)
    check = 98 - (int(digits) % 97)
    return f"{country}{check:02d}{bban}"


def _make_luhn(prefix15: str) -> str:
    total = 0
    for idx, ch in enumerate(reversed(prefix15)):
        digit = int(ch)
        if idx % 2 == 0:
            doubled = digit * 2
            digit = doubled - 9 if doubled > 9 else doubled
        total += digit
    return prefix15 + str((10 - (total % 10)) % 10)


def _make_fr_nir(prefix13: str) -> str:
    norm = prefix13.replace("2A", "19").replace("2B", "18")
    key = 97 - (int(norm) % 97)
    return f"{prefix13} {key:02d}"


def test_checksum_validated_iban_card_nir_ssn_ipv4_and_fr_phone() -> None:
    valid_iban = _make_iban("FR", "12345678901234567890123")
    bad_iban = valid_iban[:2] + ("00" if valid_iban[2:4] != "00" else "01") + valid_iban[4:]
    valid_card = _make_luhn("411111111111111")
    bad_card = valid_card[:-1] + str((int(valid_card[-1]) + 1) % 10)
    valid_nir = _make_fr_nir("185052A123456")
    bad_nir = valid_nir[:-2] + f"{(int(valid_nir[-2:]) % 97) + 1:02d}"
    excerpt = (
        f"IBAN {valid_iban} bad {bad_iban} "
        f"Card {valid_card} bad {bad_card} "
        f"NIR {valid_nir} bad {bad_nir} "
        "SSN 123-45-6789 bad 666-45-6789 bad 900-45-6789 "
        "IP 10.20.30.40 version 1.2.3.4.5 "
        "Tel 01 42 68 53 00"
    )
    redacted = redact(excerpt, RuleBasedDetector())
    assert "[IBAN]" in redacted.text
    assert valid_iban not in redacted.text
    assert "[CREDIT_CARD]" in redacted.text
    assert valid_card not in redacted.text
    assert "[FR_NIR]" in redacted.text
    assert valid_nir not in redacted.text
    assert "[US_SSN]" in redacted.text
    assert "123-45-6789" not in redacted.text
    assert redacted.text.count("[US_SSN]") == 1
    assert "bad [NUMBER] bad [NUMBER]" in redacted.text
    assert [s.kind for s in RuleBasedDetector().detect("666-45-6789, 900-45-6789")] == ["number", "number"]
    assert [s.kind for s in RuleBasedDetector().detect(bad_card)] == ["number"]
    assert "[IP_ADDRESS]" in redacted.text
    assert "10.20.30.40" not in redacted.text
    assert "version 1.2.3.4.5" in redacted.text
    assert "[PHONE]" in redacted.text
    assert "01 42 68 53 00" not in redacted.text
    assert bad_iban in redacted.text
    assert bad_nir in redacted.text
    assert redacted.text.count("[IBAN]") == 1
    assert redacted.text.count("[CREDIT_CARD]") == 1
    assert redacted.text.count("[FR_NIR]") == 1
    assert redacted.text.count("[NUMBER]") == 3


def test_composite_detector_merges_ner_and_checksum_rules() -> None:
    class FakeNer:
        def detect(self, text: str) -> list[pii.Span]:
            idx = text.find("Marie Curie")
            return [pii.Span(idx, idx + len("Marie Curie"), "person")] if idx >= 0 else []

    iban = _make_iban("DE", "370400440532013000")
    composite = pii.CompositeDetector((FakeNer(), RuleBasedDetector()))
    result = redact(f"Marie Curie sent {iban} via 192.168.1.1", composite)
    assert result.text == "[PERSON] sent [IBAN] via [IP_ADDRESS]"
    assert result.count == 3


def test_iban_followed_by_uppercase_tokens_and_sentence_final_ipv4() -> None:
    de_iban = "DE89 3704 0044 0532 0130 00"
    gb_iban = "GB29 NWBK 6016 1331 9268 19"
    fr_iban_raw = _make_iban("FR", "12345678901234567890123")
    fr_iban = " ".join(fr_iban_raw[i : i + 4] for i in range(0, len(fr_iban_raw), 4))
    text = (
        f"Account {de_iban} EUR, {gb_iban} GBP, {fr_iban} BIC TESTFRPP, "
        f"lower {de_iban.lower()} EUR, nbsp {de_iban.replace(' ', '\u00a0')} EUR. "
        "Server at 192.168.1.1. Proxy 10.0.0.1:8080 and version 1.2.3.4.5. "
        "Card 4111 1111 1111 1111 123."
    )
    redacted = redact(text, RuleBasedDetector())
    expected = (
        "Account [IBAN] EUR, [IBAN] GBP, [IBAN] BIC TESTFRPP, "
        "lower [IBAN] EUR, nbsp [IBAN] EUR. "
        "Server at [IP_ADDRESS]. Proxy [IP_ADDRESS]:8080 and version 1.2.3.4.5. "
        "Card [CREDIT_CARD]."
    )
    assert redacted.text == expected
    assert redacted.count == 8


def test_token_scanner_preserves_separators_and_handles_non_ascii_digits() -> None:
    detector = RuleBasedDetector()
    sep_text = (
        "DE89 3704 0044 0532 0130 00  EUR | "
        "DE89 3704 0044 0532 0130 00 - note | "
        "4111 1111 1111 1111 - Visa | "
        "4111\u00a01111\u00a01111\u00a01111 | "
        "DE89 3704 0044 0532 0130 00-"
    )
    assert (
        redact(sep_text, detector).text
        == "[IBAN]  EUR | [IBAN] - note | [CREDIT_CARD] - Visa | [CREDIT_CARD] | [IBAN]-"
    )
    assert redact("4111 1111 1111 1111 ", detector).text == "[CREDIT_CARD] "
    assert pii.Span(0, 19, "credit_card") in detector.detect("4111 1111 1111 1111 123")
    assert redact("1234567890123\u00b2", detector).count == 0
    assert redact("4111111111111111\u00b2", detector).text == "[CREDIT_CARD]\u00b2"
    assert redact("DE89370400440532013000\u00df", detector).text == "[IBAN]\u00df"
    assert redact("Ref AB12 DE89 3704 0044 0532 0130 00 EUR", detector).text == "Ref AB12 [IBAN] EUR"
    assert (
        redact("Account DE89 3704 0044 0532 0130 00 EUR TRANSFER REFERENCE", detector).text
        == "Account [IBAN] EUR TRANSFER REFERENCE"
    )


def test_find_cards_does_not_skip_valid_cards_or_nbsp_groups() -> None:
    detector = RuleBasedDetector()
    for sep in ("\u00a0", " ", "-"):
        prefixed = f"2026{sep}4111{sep}1111{sep}1111{sep}1111"
        assert pii.Span(5, 24, "credit_card") in detector.detect(prefixed)
        assert redact(prefixed, detector).text == "[CREDIT_CARD]"
    two_nbsp = "4111\u00a01111\u00a01111\u00a01111\u00a04111\u00a01111\u00a01111\u00a01111"
    two_spans = detector.detect(two_nbsp)
    assert pii.Span(0, 19, "credit_card") in two_spans
    assert pii.Span(20, 39, "credit_card") in two_spans
    assert redact(two_nbsp, detector).text == "[CREDIT_CARD]"
    two_compact = "4111111111111111\u00a04111111111111111"
    compact_spans = detector.detect(two_compact)
    assert pii.Span(0, 16, "credit_card") in compact_spans
    assert pii.Span(17, 33, "credit_card") in compact_spans
    assert redact(two_compact, detector).text == "[CREDIT_CARD]"


def test_digit_runs_preserve_standalone_numbers_next_to_digit_led_words() -> None:
    detector = RuleBasedDetector()
    assert redact("account 123456789\u00a01st", detector) == pii.Redaction("account [NUMBER]\u00a01st", 1)
    assert redact("account 123456789 1st", detector) == pii.Redaction("account [NUMBER] 1st", 1)
    assert redact("account 123456789\u00a0end", detector) == pii.Redaction("account [NUMBER]\u00a0end", 1)
    assert redact("1234 5678 9012\u00a01st", detector) == pii.Redaction("[NUMBER]\u00a01st", 1)
    assert redact("v2\u00a0123456789", detector) == pii.Redaction("v2\u00a0[NUMBER]", 1)
    assert redact("part ABC123456789XYZ", detector).count == 0


def test_narrow_no_break_space_french_typography_is_redacted() -> None:
    detector = RuleBasedDetector()
    nnbsp = "\u202f"
    assert redact(f"4111{nnbsp}1111{nnbsp}1111{nnbsp}1111", detector) == pii.Redaction("[CREDIT_CARD]", 1)
    assert redact(
        f"FR14{nnbsp}2004{nnbsp}1010{nnbsp}0505{nnbsp}0001{nnbsp}3M02{nnbsp}606", detector
    ) == pii.Redaction("[IBAN]", 1)
    assert redact(f"06{nnbsp}12{nnbsp}34{nnbsp}56{nnbsp}78", detector) == pii.Redaction("[PHONE]", 1)
    assert redact(f"1{nnbsp}85{nnbsp}05{nnbsp}78{nnbsp}006{nnbsp}084{nnbsp}91", detector) == pii.Redaction(
        "[FR_NIR]", 1
    )
    assert redact(f"123{nnbsp}456{nnbsp}789", detector) == pii.Redaction("[NUMBER]", 1)
    assert redact(f"06{nnbsp}12{nnbsp}34{nnbsp}56{nnbsp}78\u00a0end", detector) == pii.Redaction(
        "[PHONE]\u00a0end", 1
    )


@pytest.mark.parametrize(
    "hostile",
    [
        "FR00" + " A" * 100_000,
        "AA00 " * 100_000,
        "AA0012345678901" + " " * 100_000,
        "4" + " 1" * 200_000,
        "4111 " * 100_000,
        "411111111111111" + " " * 100_000,
        "1.2.3.4." * 100_000,
        "01 23 " * 100_000,
        "185052A123456 " * 50_000,
    ],
    ids=[
        "iban-spaced",
        "iban-repeat",
        "iban-trailing-spaces",
        "card-spaced",
        "card-repeat",
        "card-trailing-spaces",
        "dotted-ipv4",
        "fr-phone",
        "fr-nir",
    ],
)
def test_new_patterns_stay_linear_on_hostile_input(hostile: str) -> None:
    started = time.monotonic()
    redact(hostile, RuleBasedDetector())
    assert time.monotonic() - started < 10


def test_docling_cpu_threads_is_bounded() -> None:
    threads = docling_backend._cpu_threads()
    assert 1 <= threads <= 4
