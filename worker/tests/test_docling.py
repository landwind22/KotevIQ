"""Reads real PDFs with Docling and the bundled models (FR-01, FR-80, ADR-0067).

These run where Docling and the models are installed, which CI's `read-pdfs` job does. They are
skipped elsewhere, unless KOTEV_REQUIRE_MODELS is set.
"""

from __future__ import annotations

import base64
import hashlib
import os
import re
import socket
import struct
import time
from collections.abc import Iterator
from pathlib import Path

import pdf_samples
import pytest
from support import assert_conforms

from kotev_worker import docling_backend, parse

BACKENDS = docling_backend.available()
READS_PDF = any(".pdf" in backend.suffixes for backend in BACKENDS)

pytestmark = pytest.mark.skipif(
    not READS_PDF and "KOTEV_REQUIRE_MODELS" not in os.environ,
    reason="Docling or its models are not installed",
)

INVITATION: list[pdf_samples.Line] = [
    (72, 770, 20, "Invitation to Tender 2027-014"),
    (72, 720, 15, "4 Quality and safety"),
    (72, 690, 11, "4.1 The contractor shall hold a valid ISO 9001 certificate."),
    (72, 660, 11, "4.2 The contractor shall submit a method statement for the works."),
]
FRENCH: list[pdf_samples.Line] = [
    (72, 770, 20, "Appel d'offres 2027-014"),
    (72, 720, 15, "4 Qualité et sécurité"),
    (72, 690, 12, "Le soumissionnaire doit présenter une attestation ISO 9001 en vigueur."),
    (72, 660, 12, "Le délai d'exécution des travaux est de trente jours."),
]


@pytest.fixture(scope="module")
def backend() -> parse.Backend:
    """One backend for all tests, because it loads the models once."""
    assert READS_PDF, "Docling or its models are missing"
    return parse.Remembering(BACKENDS[0])


@pytest.fixture(autouse=True)
def no_internet(monkeypatch: pytest.MonkeyPatch) -> Iterator[None]:
    """Fails a test that looks up or calls another machine, also when a library hides the refusal."""
    asked: list[object] = []

    def refuse(*address: object, **_options: object) -> None:
        asked.append(address)
        raise OSError("no internet in this test")

    monkeypatch.setattr(socket, "getaddrinfo", refuse)
    monkeypatch.setattr(socket, "create_connection", refuse)
    yield
    assert asked == []


def read(
    backend: parse.Backend, tmp_path: Path, name: str, data: bytes
) -> tuple[parse.PreflightResult, list[str]]:
    path = tmp_path / name
    path.write_bytes(data)
    report = parse.preflight_file(str(path), [backend])
    assert_conforms(report, "preflight.result.json")
    result = parse.parse_file(str(path), [backend])
    assert_conforms(result, "parse.result.json")
    return report, [page["text"] for page in result["pages"]]


def test_fr_01_a_typed_pdf_keeps_its_clauses_and_pages(backend: parse.Backend, tmp_path: Path) -> None:
    second: list[pdf_samples.Line] = [(72, 770, 11, "5.1 Bids close at 16:00 on 10 March 2027.")]
    report, pages = read(backend, tmp_path, "itt.pdf", pdf_samples.typed([INVITATION, second]))
    assert (report["pages_unreadable"], report["pages_scanned"]) == (0, 0)
    assert len(pages) == 2
    assert "4.1 The contractor shall hold a valid ISO 9001 certificate." in pages[0]
    assert "4.2 The contractor shall submit a method statement for the works." in pages[0]
    assert "5.1 Bids close at 16:00 on 10 March 2027." in pages[1]


def test_fr_106_the_letterhead_of_a_pdf_is_kept_apart_from_its_pages(
    backend: parse.Backend, tmp_path: Path
) -> None:
    letterhead: list[pdf_samples.Line] = [
        (72, 815, 8, "Kestrel Marine Ltd - HSE plan"),
        (72, 25, 8, "Kestrel Marine Ltd, 4 Harbour Road, Warri"),
    ]
    body: list[pdf_samples.Line] = [
        (72, 720 - 30 * n, 11, f"{n}. The yard issues hot work permits for shift number {n} of the works.")
        for n in range(1, 18)
    ]
    path = tmp_path / "plan.pdf"
    path.write_bytes(pdf_samples.typed([[*letterhead, *body]] * 2))
    parsed = parse.parse_file(str(path), [backend])
    margins = parsed["margins"].split("\n\n")
    assert any("HSE plan" in margin for margin in margins), parsed
    assert any("Kestrel Marine Ltd" in margin and "Harbour Road" in margin for margin in margins), parsed
    assert not any("HSE plan" in margin and "Harbour Road" in margin for margin in margins), parsed
    assert all("hot work permits" in page["text"] for page in parsed["pages"])


def _ruled_table_pdf() -> bytes:
    rows = [
        ("Item", "Description", "Quantity"),
        ("1", "Steel pipe, 12 inch", "340"),
        ("2", "Gate valve", "18"),
        ("3", "Pressure gauge", "25"),
    ]
    xs, ys = [72, 140, 380, 500], [700, 670, 640, 610, 580]
    lines: list[pdf_samples.Line] = [(72, 770, 11, "The supplier shall deliver the items of this schedule.")]
    lines += [
        (x + 6, y - 20, 11, cell)
        for y, row in zip(ys, rows, strict=False)
        for x, cell in zip(xs, row, strict=False)
    ]
    return pdf_samples.typed([lines], pdf_samples.grid(xs, ys))


def test_fr_01_a_table_keeps_each_figure_in_its_row(backend: parse.Backend, tmp_path: Path) -> None:
    _, pages = read(backend, tmp_path, "boq.pdf", _ruled_table_pdf())
    table = [
        [cell.strip() for cell in line.split("|")[1:-1]] for line in pages[0].splitlines() if "|" in line
    ]
    assert ["1", "Steel pipe, 12 inch", "340"] in table
    assert ["2", "Gate valve", "18"] in table


@pytest.mark.parametrize(
    ("lines", "expected"),
    [
        (INVITATION, "The contractor shall hold a valid ISO 9001 certificate."),
        (FRENCH, "Le soumissionnaire doit présenter une attestation ISO 9001 en vigueur."),
        (FRENCH, "Le délai d'exécution des travaux est de trente jours."),
    ],
    ids=["english", "french", "french-accents"],
)
def test_fr_80_a_scan_is_read_and_says_so(
    backend: parse.Backend, tmp_path: Path, lines: list[pdf_samples.Line], expected: str
) -> None:
    report, pages = read(backend, tmp_path, "scan.pdf", pdf_samples.scanned(pdf_samples.typed([lines])))
    assert (report["pages_unreadable"], report["pages_scanned"]) == (0, 1)
    assert report["ocr_confidence"] is not None
    assert report["ocr_confidence"] >= 80
    assert expected in pages[0].replace("\N{RIGHT SINGLE QUOTATION MARK}", "'")


def test_fr_80_a_skewed_faded_french_scan_preserves_accents_and_clauses(
    backend: parse.Backend, tmp_path: Path
) -> None:
    data = pdf_samples.degraded_scan(pdf_samples.typed([FRENCH]))
    report, pages = read(backend, tmp_path, "fr_degraded.pdf", data)
    assert (report["pages_unreadable"], report["pages_scanned"]) == (0, 1)
    assert report["ocr_confidence"] is not None
    assert report["ocr_confidence"] >= 70
    text = pages[0].replace("\N{RIGHT SINGLE QUOTATION MARK}", "'")
    for expected in ("Qualité et sécurité", "présenter", "délai d'exécution", "ISO 9001"):
        assert expected in text, text


def test_fr_80_a_scanned_ruled_table_keeps_its_rows_and_figures(
    backend: parse.Backend, tmp_path: Path
) -> None:
    report, pages = read(backend, tmp_path, "boq_scan.pdf", pdf_samples.scanned(_ruled_table_pdf()))
    assert (report["pages_unreadable"], report["pages_scanned"]) == (0, 1)
    assert report["ocr_confidence"] is not None
    assert report["ocr_confidence"] >= 70
    table = [
        [cell.strip() for cell in line.split("|")[1:-1]] for line in pages[0].splitlines() if "|" in line
    ]
    assert ["1", "Steel pipe, 12 inch", "340"] in table, pages[0]
    assert ["2", "Gate valve", "18"] in table, pages[0]


def test_fr_80_a_photo_among_scans_is_unreadable_and_the_blank_back_of_a_sheet_is_not(
    backend: parse.Backend, tmp_path: Path
) -> None:
    from PIL import Image, ImageDraw  # noqa: PLC0415 - comes with Docling

    page = pdf_samples.images(pdf_samples.typed([INVITATION]))[0]
    back = Image.effect_noise(page.size, 6).point(lambda shade: min(shade + 110, 255))
    photo = Image.effect_noise(page.size, 90)
    ImageDraw.Draw(photo).ellipse((300, 500, 1300, 1700), fill=40)
    drawing = Image.new("L", page.size, 255)
    ImageDraw.Draw(drawing).rectangle((300, 500, 1300, 1700), outline=0, width=9)
    report, pages = read(backend, tmp_path, "mixed.pdf", pdf_samples.pictures([page, back, photo, drawing]))
    assert report["pages_unreadable"] == 2
    assert len(pages) == 2
    assert pages[1] == ""


def test_fr_80_typed_and_scanned_pages_of_one_file_keep_their_numbers_and_headings(
    backend: parse.Backend, tmp_path: Path
) -> None:
    import pypdfium2  # noqa: PLC0415

    body: list[pdf_samples.Line] = [
        (72, 770, 11, "The contractor shall insure the works for their full value.")
    ]
    joined = pypdfium2.PdfDocument.new()
    for part in (
        pdf_samples.typed([INVITATION]),
        pdf_samples.scanned(pdf_samples.typed([body])),
        pdf_samples.typed([body]),
    ):
        joined.import_pages(pypdfium2.PdfDocument(part))
    path = tmp_path / "joined.pdf"
    joined.save(path)
    parsed = parse.parse_file(str(path), [backend])
    assert_conforms(parsed, "parse.result.json")
    pages = parsed["pages"]
    assert [(page["number"], page["ocr_used"]) for page in pages] == [(1, False), (2, True), (3, False)]
    assert pages[1]["ocr_confidence"] is not None
    assert 0 <= pages[1]["ocr_confidence"] <= 100
    assert pages[1]["page_kind"] == "scan"
    assert pages[0]["page_kind"] == "native"
    assert parsed["ocr_provenance"] is not None
    assert parsed["ocr_provenance"]["pages_ocr"] == 1
    assert parsed["ocr_provenance"]["engine"] == "rapidocr-onnxruntime"
    assert any(block["bbox"] is not None for block in pages[1]["blocks"])
    crop = docling_backend.render_crop(str(path), 2, (0.0, 0.0, 1.0, 0.5), max_width=480)
    assert_conforms(crop, "render_crop.result.json")
    assert isinstance(crop["width"], int)
    assert crop["width"] <= 480
    assert all(body[0][3] in page["text"] for page in pages[1:])
    assert all(any("Quality and safety" in heading for heading in page["heading_path"]) for page in pages[1:])


def test_fr_80_a_stamp_on_a_scan_does_not_hide_its_text(backend: parse.Backend, tmp_path: Path) -> None:
    import pypdfium2  # noqa: PLC0415

    stamped = pypdfium2.PdfDocument(pdf_samples.typed([[(400, 20, 9, "Page 1 of 1")]]))
    scan = pypdfium2.PdfDocument(pdf_samples.scanned(pdf_samples.typed([INVITATION])))
    under = scan.page_as_xobject(0, stamped).as_pageobject()
    page = stamped[0]
    page.insert_obj(under)
    page.gen_content()
    path = tmp_path / "stamped.pdf"
    stamped.save(path)
    _, pages = read(backend, tmp_path, "stamped.pdf", path.read_bytes())
    assert "The contractor shall hold a valid ISO 9001 certificate." in pages[0]


def test_fr_80_a_locked_pdf_asks_for_nothing_and_is_refused(backend: parse.Backend, tmp_path: Path) -> None:
    path = tmp_path / "locked.pdf"
    path.write_bytes(pdf_samples.locked(pdf_samples.typed([INVITATION])))
    assert parse.preflight_file(str(path), [backend])["password_protected"]
    with pytest.raises(parse.Refusal) as refused:
        parse.parse_file(str(path), [backend])
    assert refused.value.reason == "password_protected"


def test_fr_80_a_blank_page_is_no_unreadable_page(backend: parse.Backend, tmp_path: Path) -> None:
    report, pages = read(backend, tmp_path, "blank.pdf", pdf_samples.typed([INVITATION, []]))
    assert report["pages_unreadable"] == 0
    assert len(pages) == 2


def test_fr_80_a_scanned_picture_file_is_read(backend: parse.Backend, tmp_path: Path) -> None:
    path = tmp_path / "page.png"
    pdf_samples.images(pdf_samples.typed([INVITATION]))[0].save(path)
    report, pages = read(backend, tmp_path, "page.png", path.read_bytes())
    assert (report["pages_unreadable"], report["pages_scanned"]) == (0, 1)
    assert "The contractor shall hold a valid ISO 9001 certificate." in pages[0]


def test_fr_80_pages_left_over_when_the_time_is_up_count_as_unreadable(
    backend: parse.Backend, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(docling_backend, "PART_PAGES", 1)
    monkeypatch.setattr(parse, "READ_SECONDS", 0.001)
    path = tmp_path / "long.pdf"
    path.write_bytes(pdf_samples.typed([INVITATION, INVITATION, INVITATION]))
    assert parse.preflight_file(str(path), [backend])["pages_unreadable"] in {2, 3}


def test_fr_80_a_damaged_pdf_is_unreadable_and_the_next_file_is_read(
    backend: parse.Backend, tmp_path: Path
) -> None:
    path = tmp_path / "damaged.pdf"
    path.write_bytes(b"%PDF-1.7 and then nothing")
    assert parse.preflight_file(str(path), [backend])["pages_unreadable"] == 1
    with pytest.raises(parse.Refusal) as refused:
        parse.parse_file(str(path), [backend])
    assert refused.value.reason == "unreadable"
    read(backend, tmp_path, "itt.pdf", pdf_samples.typed([INVITATION]))


def _word_retention(expected_lines: list[pdf_samples.Line], actual_text: str) -> float:
    def normalize(s: str) -> list[str]:
        return re.findall(r"[^\W_]+", s.lower().replace("\N{RIGHT SINGLE QUOTATION MARK}", "'"))

    expected_words = [w for _, _, _, line in expected_lines for w in normalize(line)]
    actual_words = set(normalize(actual_text))
    if not expected_words:
        return 1.0
    return sum(1 for w in expected_words if w in actual_words) / len(expected_words)


def test_stage4_epc_degraded_scans_tables_critical_fields_and_timing(
    backend: parse.Backend, tmp_path: Path
) -> None:
    import pypdfium2  # noqa: PLC0415

    critical_lines: list[pdf_samples.Line] = [
        (72, 770, 12, "4.1 Hold ISO 45001, API 5L-X65, and ASME B16.5 compliance."),
        (72, 735, 12, "4.2 Post USD 5,000 for 100 mm pipe by 25/03/2027."),
        (72, 700, 12, "4.3 Le délai d'exécution est de trente jours."),
    ]
    parts = [
        pdf_samples.typed([INVITATION]),
        pdf_samples.scanned(pdf_samples.typed([critical_lines])),
        pdf_samples.photocopy_scan(pdf_samples.typed([FRENCH]), angle=2.0),
        pdf_samples.scanned(_ruled_table_pdf()),
        pdf_samples.scanned(pdf_samples.borderless_table_pdf()),
    ]
    joined = pypdfium2.PdfDocument.new()
    for part in parts:
        joined.import_pages(pypdfium2.PdfDocument(part))
    path = tmp_path / "stage4_epc.pdf"
    joined.save(path)

    started = time.monotonic()
    parsed = parse.parse_file(str(path), [backend])
    elapsed = time.monotonic() - started
    assert_conforms(parsed, "parse.result.json")
    pages = parsed["pages"]
    assert len(pages) == 5
    assert parsed["ocr_provenance"] is not None
    assert parsed["ocr_provenance"]["pages_ocr"] == 4
    assert pages[0]["page_kind"] == "native"
    assert all(page["ocr_used"] and page["ocr_confidence"] is not None for page in pages[1:])

    for page in pages[1:]:
        for block in page["blocks"]:
            bbox = block["bbox"]
            if bbox is not None:
                assert 0.0 <= bbox[0] < bbox[2] <= 1.0
                assert 0.0 <= bbox[1] < bbox[3] <= 1.0

    clean_ret = _word_retention(critical_lines, pages[1]["text"])
    photocopy_ret = _word_retention(FRENCH, pages[2]["text"])
    critical_tokens = ["ISO 45001", "API 5L-X65", "ASME B16.5", "USD 5,000", "100 mm", "25/03/2027"]
    exact_hits = sum(1 for token in critical_tokens if token in pages[1]["text"])
    ruled_rows = [
        [cell.strip() for cell in line.split("|")[1:-1]]
        for line in pages[3]["text"].splitlines()
        if "|" in line
    ]
    borderless_text = pages[4]["text"]
    borderless_kept = sum(
        1
        for marker in ("Flange gasket", "120", "Check valve", "14", "Temperature gauge", "32")
        if marker in borderless_text
    )

    crop = docling_backend.render_crop(str(path), 2, (0.0, 0.0, 1.0, 0.5), max_width=480)
    assert_conforms(crop, "render_crop.result.json")
    png = base64.b64decode(crop["png_base64"], validate=True)
    assert png.startswith(b"\x89PNG\r\n\x1a\n")
    assert png[12:16] == b"IHDR"
    assert struct.unpack(">II", png[16:24]) == (crop["width"], crop["height"])
    assert hashlib.sha256(png).hexdigest() == crop["sha256"]

    print(
        f"stage4_ocr: pages=5 ocr=4 s_per_page={elapsed / 5:.2f} "
        f"clean_word_ret={clean_ret:.3f} photocopy_word_ret={photocopy_ret:.3f} "
        f"critical_exact={exact_hits}/{len(critical_tokens)} "
        f"ruled_hit={['1', 'Steel pipe, 12 inch', '340'] in ruled_rows} "
        f"borderless_tokens={borderless_kept}/6",
        flush=True,
    )
    assert clean_ret >= 0.80, pages[1]["text"]
    assert photocopy_ret >= 0.70, pages[2]["text"]
    assert ["1", "Steel pipe, 12 inch", "340"] in ruled_rows, pages[3]["text"]
    assert ["2", "Gate valve", "18"] in ruled_rows, pages[3]["text"]
    assert borderless_kept >= 4, borderless_text
