"""The built-in backend and the bounds `parse` puts on every backend's result."""

from __future__ import annotations

import hashlib
import io
import os
import struct
import time
import tracemalloc
import zipfile
from collections.abc import Iterator
from pathlib import Path

import pytest
from support import (
    W_NS,
    deflate_spaces,
    margin_reference,
    one_entry_zip,
    parse_pages,
    preflight,
    word_document,
    zip_bytes,
)

from kotev_worker import builtin, docling_backend, parse
from kotev_worker.parse import Document, Page, Refusal


def write(tmp_path: Path, name: str, data: bytes) -> Path:
    path = tmp_path / name
    path.write_bytes(data)
    return path


def texts(result: parse.ParseResult) -> list[str]:
    return [page["text"] for page in result["pages"]]


def test_fr_80_a_form_feed_starts_a_page_and_the_hash_covers_the_exact_bytes(tmp_path: Path) -> None:
    data = "﻿one\r\ntwo\fthree\f".encode()
    result = parse_pages(write(tmp_path, "pack.txt", data))
    assert texts(result) == ["one\ntwo", "three"]
    assert [page["number"] for page in result["pages"]] == [1, 2]
    assert result["sha256"] == hashlib.sha256(data).hexdigest()


def test_fr_80_a_page_that_is_not_utf8_is_unreadable_and_left_out(tmp_path: Path) -> None:
    path = write(tmp_path, "mixed.txt", b"first\f\xff\xfe bad\fthird")
    assert preflight(path)["pages_unreadable"] == 1
    assert [(page["number"], page["text"]) for page in parse_pages(path)["pages"]] == [
        (1, "first"),
        (3, "third"),
    ]


def test_fr_80_a_file_with_no_readable_page_is_refused_as_unreadable(tmp_path: Path) -> None:
    with pytest.raises(Refusal) as refused:
        parse_pages(write(tmp_path, "binary.txt", b"\xff\xfe\x00\x01"))
    assert refused.value.reason == "unreadable"


def test_markdown_pages_carry_the_heading_path_above_their_content(tmp_path: Path) -> None:
    markdown = b"# 4 Scope\n## 4.2 Works ##\nThe works include\f"
    markdown += b"more works\n```\n# a comment, not a heading\n```\n#hashtag\n####### seven\f"
    markdown += b"# 5 Pricing\nRates"
    pages = parse_pages(write(tmp_path, "itt.md", markdown))["pages"]
    assert [page["heading_path"] for page in pages] == [
        ["4 Scope", "4.2 Works"],
        ["4 Scope", "4.2 Works"],
        ["5 Pricing"],
    ]
    assert "# a comment, not a heading" in pages[1]["text"]


def test_plain_text_has_no_heading_path(tmp_path: Path) -> None:
    assert (
        parse_pages(write(tmp_path, "notes.txt", b"# not markdown\nbody"))["pages"][0]["heading_path"] == []
    )


def test_docx_text_headings_and_explicit_page_breaks(tmp_path: Path) -> None:
    body = (
        '<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>4 Scope</w:t></w:r></w:p>'
        '<w:p><w:pPr><w:outlineLvl w:val="1"/></w:pPr><w:r><w:t>4.2 Works</w:t></w:r></w:p>'
        "<w:p><w:r><w:t>Supply</w:t><w:tab/><w:t>and fit</w:t>"
        '<w:br w:type="page"/><w:t>continued</w:t></w:r></w:p>'
        '<w:p><w:pPr><w:pageBreakBefore/><w:pStyle w:val="heading1"/></w:pPr>'
        "<w:r><w:t>5 Pricing</w:t></w:r></w:p>"
        "<w:p><w:r><w:t>Rates</w:t></w:r></w:p>"
    )
    pages = parse_pages(write(tmp_path, "itt.docx", word_document(body)))["pages"]
    assert [page["text"] for page in pages] == [
        "4 Scope\n4.2 Works\nSupply\tand fit",
        "continued",
        "5 Pricing\nRates",
    ]
    assert [page["heading_path"] for page in pages] == [
        ["4 Scope", "4.2 Works"],
        ["4 Scope", "4.2 Works"],
        ["5 Pricing"],
    ]


REVISION = 'w:id="1" w:author="a" w:date="2026-01-01T00:00:00Z"'


def test_fr_106_the_letterhead_of_a_docx_is_no_part_of_a_page(tmp_path: Path) -> None:
    def line(text: str) -> str:
        return f"<w:p><w:r><w:t>{text}</w:t></w:r></w:p>"

    margins = {
        "header1": line("KESTREL  MARINE LTD") + line("HSE plan"),
        "header2": line("HSE plan"),
        "footer1": line("Page 1"),
        "footer2": "<w:p><w:r></w:p>",  # damaged
        "comments": line("not in a margin"),
    }
    file = word_document(line("The yard issues hot work permits."), margins)
    parsed = parse_pages(write(tmp_path, "plan.docx", file))
    assert parsed["margins"] == "KESTREL MARINE LTD\nHSE plan\n\nHSE plan\n\nPage 1"
    assert [page["text"] for page in parsed["pages"]] == ["The yard issues hot work permits."]
    pack = parse_pages(write(tmp_path, "pack.zip", zip_bytes({"a/plan.docx": file, "b/plan.docx": file})))
    assert pack["margins"] == ""


def repacked(data: bytes, name: str, method: int) -> bytes:
    """The same archive with the part `name` packed in another way."""
    file = io.BytesIO()
    old = zipfile.ZipFile(io.BytesIO(data))
    with old, zipfile.ZipFile(file, "w", zipfile.ZIP_DEFLATED) as new:
        for entry in old.namelist():
            new.writestr(entry, old.read(entry), method if entry == name else None)
    return file.getvalue()


def test_headers_past_the_limit_are_left_out(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    text = "<w:p><w:r><w:t>Kestrel Marine</w:t></w:r></w:p>"
    long = f"<w:p><w:r><w:t>Saipem</w:t></w:r></w:p><!--{'x' * 1000}-->"
    file = word_document(text, {"header1": long, "header2": text})
    monkeypatch.setattr(builtin, "MAX_MARGIN_XML_BYTES", 1000)
    assert parse_pages(write(tmp_path, "plan.docx", file))["margins"] == "Kestrel Marine"
    # A header that is never read takes no room from the next one.
    two = word_document(text, {"header1": f"<!--{'x' * 650}-->", "header2": text})
    unread = repacked(two, "word/header1.xml", zipfile.ZIP_BZIP2)
    assert parse_pages(write(tmp_path, "plan.docx", two))["margins"] == ""
    assert parse_pages(write(tmp_path, "plan.docx", unread))["margins"] == "Kestrel Marine"
    # One that would make too many pages does not cost the document.
    monkeypatch.setattr(parse, "MAX_PAGES", 2)
    breaks = '<w:p><w:r><w:t>x</w:t><w:br w:type="page"/></w:r></w:p>' * 3
    file = word_document(text, {"header1": breaks, "header2": text})
    assert parse_pages(write(tmp_path, "plan.docx", file))["margins"] == "Kestrel Marine"
    settings = f"<w:evenAndOddHeaders/><!--{'x' * 1000}-->"
    even = f"<w:sectPr>{margin_reference('header1', 'even')}</w:sectPr>"
    file = word_document(text, {"header1": text, "settings": settings}, even)
    assert parse_pages(write(tmp_path, "plan.docx", file))["margins"] == ""


def test_fr_106_the_margins_never_end_within_a_word() -> None:
    # "AcmeX" cut after four letters would read as the name "Acme".
    most = parse.MAX_MARGIN_CHARS
    fits = "x" * (most - 5) + " Acme"
    assert parse.margin_lines([fits]) == fits
    assert parse.margin_lines([f"{fits} Oil"]) == fits
    assert parse.margin_lines([f"{fits}\nOil"]) == fits
    assert parse.margin_lines([fits, "Oil"]) == fits
    assert parse.margin_lines([fits[1:], "Oil"]) == fits[1:]
    assert parse.margin_lines([f"{fits}X"]) == "x" * (most - 5)
    assert parse.margin_lines(["x" * (most + 1)]) == ""


def test_fr_106_only_a_header_that_word_shows_says_whose_document_it_is(tmp_path: Path) -> None:
    def margins_of(sections: str, settings: str = "") -> list[str]:
        names = ("header1", "header2", "footer1")
        parts = {name: f"<w:p><w:r><w:t>{name}</w:t></w:r></w:p>" for name in names}
        file = word_document("<w:p/>", {**parts, "settings": settings}, sections)
        return str(parse_pages(write(tmp_path, "plan.docx", file))["margins"]).split("\n\n")

    def section(*content: str) -> str:
        return f"<w:sectPr>{''.join(content)}</w:sectPr>"

    every, first = margin_reference("header1"), margin_reference("header2", "first")
    even = margin_reference("footer1", "even")
    assert margins_of(section(every, first, even)) == ["header1"]
    assert margins_of(section(every, first, '<w:titlePg w:val="0"/>')) == ["header1"]
    assert margins_of(section(every, first, "<w:titlePg/>")) == ["header1", "header2"]
    assert margins_of(section(every, even), "<w:evenAndOddHeaders/>") == ["header1", "footer1"]
    assert margins_of(section(every, even), '<w:evenAndOddHeaders w:val="false"/>') == ["header1"]
    # A later section takes over what it does not set itself.
    assert margins_of(section(first) + section("<w:titlePg/>")) == ["header2"]
    assert margins_of(section(first, "<w:titlePg/>") + section(every)) == ["header1", "header2"]
    # What the section was before a tracked change.
    former = f"<w:sectPrChange>{section(first, '<w:titlePg/>')}</w:sectPrChange>"
    assert margins_of(section(every, former)) == ["header1"]
    assert margins_of("") == [""]


def test_a_header_that_inflates_past_its_declared_size_does_not_fill_memory() -> None:
    text = "<w:p><w:r><w:t>The yard issues hot work permits.</w:t></w:r></w:p>"
    file = bytearray(word_document(text, {"header1": " " * (64 << 20)}))
    declared = file.rfind(b"PK\x01\x02") + 24
    file[declared : declared + 4] = (100).to_bytes(4, "little")
    assert len(file) < 200_000
    tracemalloc.start()
    try:
        read = builtin.read_docx(bytes(file))
        _, peak = tracemalloc.get_traced_memory()
    finally:
        tracemalloc.stop()
    assert (read.margins, len(read.pages)) == ("", 1)
    assert peak < 8 << 20, peak


@pytest.mark.filterwarnings("ignore:Duplicate name")
@pytest.mark.parametrize(
    "names",
    [("a/b.txt", "a/b.txt"), ("a/b.txt", "a//b.txt"), ("d" * 1000 + "/own.txt", "d" * 1000 + "/other.txt")],
)
def test_fr_106_a_pack_that_gives_two_documents_one_name_is_refused(names: tuple[str, str]) -> None:
    # The name is all that tells which document a passage is from, and so whose it is.
    file = io.BytesIO()
    with zipfile.ZipFile(file, "w") as archive:
        for name, text in zip(names, ("Kestrel Marine", "Issued to Saipem"), strict=True):
            archive.writestr(name, text)
    assert builtin.read_zip(file.getvalue()) == Document.unreadable()


@pytest.mark.parametrize("method", [zipfile.ZIP_BZIP2, zipfile.ZIP_LZMA])
def test_a_part_packed_in_a_way_that_zipfile_may_inflate_whole_is_not_read(method: int) -> None:
    text = "<w:p><w:r><w:t>Kestrel Marine</w:t></w:r></w:p>"
    file = word_document(text, {"header1": text})
    assert builtin.read_docx(repacked(file, "word/document.xml", method)) == Document.unreadable()
    without_header = builtin.read_docx(repacked(file, "word/header1.xml", method))
    assert (without_header.margins, len(without_header.pages)) == ("", 1)
    pack = zip_bytes({"a.txt": b"Kestrel Marine", "b.png": b"not read"})
    assert builtin.read_zip(repacked(pack, "a.txt", method)) == Document.unreadable()
    assert (
        builtin.read_zip(repacked(pack, "b.png", method)) == builtin.read_zip(pack) != Document.unreadable()
    )


def test_docx_deleted_and_moved_away_text_is_not_read(tmp_path: Path) -> None:
    body = (
        "<w:p><w:r><w:t>kept </w:t></w:r>"
        f"<w:del {REVISION}><w:r><w:delText>deleted</w:delText></w:r></w:del>"
        f"<w:moveFrom {REVISION}><w:r><w:t>moved</w:t></w:r></w:moveFrom>"
        f"<w:ins {REVISION}><w:r><w:t>inserted</w:t></w:r></w:ins></w:p>"
    )
    assert texts(parse_pages(write(tmp_path, "tracked.docx", word_document(body)))) == ["kept inserted"]


def paragraph(text: str, style: str | None = None) -> str:
    properties = f'<w:pPr><w:pStyle w:val="{style}"/></w:pPr>' if style else ""
    return f"<w:p>{properties}<w:r><w:t>{text}</w:t></w:r></w:p>"


def table(*rows: tuple[str, ...]) -> str:
    cells = ("".join(f"<w:tc>{paragraph(cell)}</w:tc>" for cell in row) for row in rows)
    return "<w:tbl>" + "".join(f"<w:tr>{row}</w:tr>" for row in cells) + "</w:tbl>"


# `crates/kotev-sectionalizer/tests/scan.rs` scans this exact text (WORD_TABLE).
RETURNABLES = (
    "Schedule of Returnable Documents\n"
    "Any Bid that omits one of the following documents will be rejected:\n"
    "Item  Document  Mandatory (M) / Optional (O)\n"
    "1  Certificate of incorporation of the Bidder  M\n"
    "2  Audited financial statements for 2024 and 2025  M\n"
    "3  Bid security in the form of a bank guarantee  M\n"
    "4  Company profile  O"
)


def test_fr_02_a_table_row_is_one_line_with_its_cells_two_spaces_apart(tmp_path: Path) -> None:
    body = (
        paragraph("Schedule of Returnable Documents", "Heading1")
        + paragraph("Any Bid that omits one of the following documents will be rejected:")
        + table(
            ("Item", "Document", "Mandatory (M) / Optional (O)"),
            ("1", "Certificate of incorporation of the Bidder", "M"),
            ("2", "Audited financial statements for 2024 and 2025", "M"),
            ("3", "Bid security in the form of a bank guarantee", "M"),
            ("4", "Company profile", "O"),
        )
    )
    pages = parse_pages(write(tmp_path, "schedule.docx", word_document(body)))["pages"]
    assert [(page["text"], page["heading_path"]) for page in pages] == [
        (RETURNABLES, ["Schedule of Returnable Documents"])
    ]


def test_a_cell_of_several_paragraphs_stays_on_its_row_and_a_box_keeps_its_lines(tmp_path: Path) -> None:
    two_paragraphs = f"<w:tc>{paragraph('Insurance certificates:')}{paragraph('employer liability')}</w:tc>"
    nested = table(("inner a", "inner b"))
    body = (
        f"<w:tbl><w:tr><w:tc>{paragraph('5')}</w:tc>{two_paragraphs}<w:tc>{paragraph('M')}</w:tc></w:tr>"
        f"<w:tr><w:tc>{paragraph('6')}</w:tc><w:tc>{nested}</w:tc></w:tr></w:tbl>"
        + "<w:tbl><w:tr><w:tc>"
        + paragraph("4.1 The Bidder shall sign.")
        + paragraph("4.2 Late bids are returned.")
        + "</w:tc></w:tr></w:tbl>"
    )
    assert texts(parse_pages(write(tmp_path, "cells.docx", word_document(body)))) == [
        "5  Insurance certificates: employer liability  M\n"
        "6  inner a inner b\n"
        "4.1 The Bidder shall sign.\n4.2 Late bids are returned."
    ]


def test_a_break_inside_a_cell_keeps_the_row_on_one_line_and_one_page(tmp_path: Path) -> None:
    page_break = '<w:br w:type="page"/>'
    broken = f"<w:p><w:r><w:t>Bank</w:t><w:br/><w:t>reference</w:t>{page_break}<w:t>letter</w:t></w:r></w:p>"
    body = f"<w:tbl><w:tr>{paragraph('7')}<w:tc>{broken}</w:tc><w:tc>{paragraph('M')}</w:tc></w:tr></w:tbl>"
    pages = texts(parse_pages(write(tmp_path, "breaks.docx", word_document(body))))
    assert pages == ["7  Bank reference letter  M"]


@pytest.mark.parametrize(
    ("open_tag", "close_tag"),
    [("<w:p>", "</w:p>"), ("<w:r>", "</w:r>"), ("<w:tbl><w:tr><w:tc>", "</w:tc></w:tr></w:tbl>")],
    ids=["paragraphs", "runs", "tables"],
)
def test_xml_nested_deeper_than_any_word_document_is_refused(open_tag: str, close_tag: str) -> None:
    depth = builtin.MAX_XML_DEPTH
    shallow = open_tag * 10 + "<w:p><w:r><w:t>ok</w:t></w:r></w:p>" + close_tag * 10
    assert builtin.read_docx(word_document(shallow)) != Document.unreadable()
    deep = open_tag * depth + close_tag * depth
    assert builtin.read_docx(word_document(deep)) == Document.unreadable()


def test_a_small_file_of_unclosed_paragraphs_is_refused_before_it_fills_memory() -> None:
    xml = f'<w:document xmlns:w="{W_NS}"><w:body>' + "<w:p>" * 4_000_000
    data = zip_bytes({"word/document.xml": xml.encode()})
    assert len(data) < 64 << 10
    tracemalloc.start()
    try:
        assert builtin.read_docx(data) == Document.unreadable()
        _, peak = tracemalloc.get_traced_memory()
    finally:
        tracemalloc.stop()
    assert peak < 32 << 20, peak


def test_fr_80_a_password_protected_docx_is_reported_not_failed(tmp_path: Path) -> None:
    ole = (
        b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1" + bytes(500) + "EncryptedPackage".encode("utf-16-le") + bytes(500)
    )
    path = write(tmp_path, "locked.docx", ole)
    assert preflight(path) == {
        "pages_scanned": 0,
        "pages_unreadable": 0,
        "password_protected": True,
        "ocr_confidence": None,
    }
    with pytest.raises(Refusal) as refused:
        parse.parse_file(str(path), (builtin.BuiltinBackend(),))
    assert refused.value.reason == "password_protected"


def test_fr_80_a_zip_member_with_the_encryption_flag_is_password_protected(tmp_path: Path) -> None:
    data = bytearray(word_document("<w:p/>"))
    for signature, flag_offset in ((b"PK\x03\x04", 6), (b"PK\x01\x02", 8)):
        start = 0
        while (start := data.find(signature, start)) >= 0:
            data[start + flag_offset] |= 0x1
            start += 4
    assert preflight(write(tmp_path, "zipcrypto.docx", bytes(data)))["password_protected"] is True


@pytest.mark.parametrize(
    "data",
    [
        b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1" + bytes(100),
        b"PK\x03\x04 not really a zip",
        b"",
        zip_bytes({"word/other.xml": b"<a/>"}),
        zip_bytes({"word/document.xml": b"<w:document><unclosed>"}),
    ],
    ids=["legacy-doc", "truncated-zip", "empty", "no-main-part", "malformed-xml"],
)
def test_fr_80_an_unreadable_docx_counts_as_one_unreadable_page(tmp_path: Path, data: bytes) -> None:
    path = write(tmp_path, "broken.docx", data)
    assert preflight(path)["pages_unreadable"] == 1
    with pytest.raises(Refusal) as refused:
        parse_pages(path)
    assert refused.value.reason == "unreadable"


def test_an_entity_expansion_bomb_is_refused_before_it_expands(tmp_path: Path) -> None:
    entities = "".join(f'<!ENTITY e{n} "&e{n - 1};&e{n - 1};&e{n - 1};&e{n - 1};">' for n in range(1, 30))
    xml = f'<?xml version="1.0"?><!DOCTYPE d [<!ENTITY e0 "boom">{entities}]><d>&e29;</d>'
    assert (
        preflight(write(tmp_path, "laughs.docx", zip_bytes({"word/document.xml": xml.encode()})))[
            "pages_unreadable"
        ]
        == 1
    )


def test_an_external_entity_is_never_resolved(tmp_path: Path) -> None:
    secret = write(tmp_path, "secret.txt", b"the secret")
    xml = (
        f'<?xml version="1.0"?><!DOCTYPE d [<!ENTITY x SYSTEM "file://{secret}">]>'
        f'<w:document xmlns:w="{W_NS}"><w:body><w:p><w:r><w:t>&x;</w:t></w:r></w:p></w:body></w:document>'
    )
    path = write(tmp_path, "xxe.docx", zip_bytes({"word/document.xml": xml.encode()}))
    with pytest.raises(Refusal) as refused:
        parse_pages(path)
    assert refused.value.reason == "unreadable"


def test_a_docx_whose_part_declares_more_than_the_limit_is_refused_without_inflating(tmp_path: Path) -> None:
    bomb = one_entry_zip("word/document.xml", deflate_spaces(96), 96 << 20)
    assert len(bomb) < 200_000
    assert preflight(write(tmp_path, "bomb.docx", bomb))["pages_unreadable"] == 1


def test_zipfile_never_inflates_past_the_declared_size() -> None:
    # read_docx relies on this: a part that lies about its size fails its CRC check instead.
    lying = one_entry_zip("word/document.xml", deflate_spaces(8), 1000)
    with zipfile.ZipFile(io.BytesIO(lying)) as archive, pytest.raises(zipfile.BadZipFile):
        archive.read("word/document.xml")


def test_an_archive_declaring_too_many_entries_is_refused_before_zipfile_reads_it() -> None:
    data = bytearray(zip_bytes({"word/document.xml": b"<a/>"}))
    end = data.rfind(b"PK\x05\x06")
    data[end + 10 : end + 12] = (builtin.MAX_ZIP_ENTRIES + 1).to_bytes(2, "little")
    assert builtin.read_docx(bytes(data)) == Document.unreadable()


def test_an_archive_with_too_many_entries_is_refused(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(builtin, "MAX_ZIP_ENTRIES", 3)
    many = zip_bytes({f"word/media/{n}.bin": b"" for n in range(3)} | {"word/document.xml": b"<a/>"})
    assert builtin.read_docx(many) == Document.unreadable()


def test_a_file_type_no_backend_reads_is_unsupported(tmp_path: Path) -> None:
    with pytest.raises(Refusal) as refused:
        preflight(write(tmp_path, "drawing.dwg", b"AC1032"))
    assert refused.value.reason == "unsupported_format"


def test_a_missing_file_a_directory_and_an_oversized_file(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (tmp_path / "folder.txt").mkdir()
    monkeypatch.setattr(parse, "MAX_FILE_BYTES", 8)
    cases = {"gone.txt": "file_not_found", "folder.txt": "unreadable"}
    write(tmp_path, "big.txt", b"123456789")
    cases["big.txt"] = "too_large"
    for name, reason in cases.items():
        with pytest.raises(Refusal) as refused:
            preflight(tmp_path / name)
        assert refused.value.reason == reason, name


@pytest.mark.skipif(not hasattr(os, "mkfifo"), reason="POSIX only")
def test_a_fifo_is_refused_instead_of_blocking(tmp_path: Path) -> None:
    os.mkfifo(tmp_path / "pipe.txt")
    with pytest.raises(Refusal) as refused:
        preflight(tmp_path / "pipe.txt")
    assert refused.value.reason == "unreadable"


def test_too_many_pages_is_refused_while_building(tmp_path: Path) -> None:
    with pytest.raises(Refusal) as refused:
        preflight(write(tmp_path, "feeds.txt", b"\f" * parse.MAX_PAGES + b"x"))
    assert refused.value.reason == "too_large"
    builder = parse.PageBuilder()
    for _ in range(parse.MAX_PAGES):
        builder.end_page()
    with pytest.raises(Refusal):
        builder.end_page()


class FakeBackend:
    def __init__(self, document: Document) -> None:
        self.document = document

    @property
    def suffixes(self) -> frozenset[str]:
        return frozenset({".fake"})

    def read(self, data: bytes, suffix: str, until: float) -> Document:
        return self.document


def test_a_page_longer_than_the_schema_allows_is_refused(tmp_path: Path) -> None:
    backend = FakeBackend(Document((Page(1, "x" * (parse.MAX_PAGE_CHARS + 1)),)))
    with pytest.raises(Refusal) as refused:
        parse.parse_file(str(write(tmp_path, "a.fake", b"")), (backend,))
    assert refused.value.reason == "too_large"


def test_heading_paths_are_cut_to_the_schema_bounds_keeping_the_outermost(tmp_path: Path) -> None:
    path_in = tuple(f"{n}" + "h" * 2000 for n in range(40))
    backend = FakeBackend(Document((Page(1, "body", path_in),)))
    page = parse.parse_file(str(write(tmp_path, "a.fake", b"")), (backend,))["pages"][0]
    assert len(page["heading_path"]) == parse.MAX_HEADING_DEPTH
    assert page["heading_path"][0] == path_in[0][: parse.MAX_HEADING_CHARS]


def test_the_first_backend_that_reads_a_type_wins(tmp_path: Path) -> None:
    path = write(tmp_path, "a.fake", b"")
    first = FakeBackend(Document((Page(1, "first"),)))
    second = FakeBackend(Document((Page(1, "second"),)))
    assert parse.parse_file(str(path), (first, second))["pages"][0]["text"] == "first"


def test_nested_docx_inside_zip_shares_cumulative_pack_budget(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(builtin, "MAX_ZIP_PACK_BYTES", 2048)
    docx_payload = zip_bytes(
        {
            "word/document.xml": (
                b'<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
                b"<w:body><w:p><w:r><w:t>" + (b"A" * 3000) + b"</w:t></w:r></w:p></w:body></w:document>"
            )
        }
    )
    assert len(docx_payload) < 2048
    outer_zip = zip_bytes({"nested.docx": docx_payload})
    with pytest.raises(Refusal) as refused:
        builtin.read_zip(outer_zip)
    assert refused.value.reason == "too_large"


def test_the_headers_of_a_docx_in_a_zip_take_nothing_from_the_pack_budget(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    text = "<w:p><w:r><w:t>Kestrel Marine</w:t></w:r></w:p>"
    monkeypatch.setattr(builtin, "MAX_ZIP_PACK_BYTES", 4096)
    pack = zip_bytes({"plan.docx": word_document(text, {"header1": f"{text}<!--{'x' * 5000}-->"})})
    read = builtin.read_zip(pack)
    assert ([page.text for page in read.pages], read.margins) == (["Kestrel Marine"], "")


def test_zip64_oversized_directory_is_refused_before_zipfile_opens() -> None:
    eocd64 = struct.pack(
        "<4sQHHIIQQQQ",
        b"PK\x06\x06",
        44,
        45,
        45,
        0,
        0,
        builtin.MAX_ZIP_ENTRIES + 1,
        builtin.MAX_ZIP_ENTRIES + 1,
        100,
        0,
    )
    locator = struct.pack("<4sIQI", b"PK\x06\x07", 0, 0, 1)
    eocd = struct.pack("<4sHHHHIIH", b"PK\x05\x06", 0, 0, 0xFFFF, 0xFFFF, 0xFFFFFFFF, 0xFFFFFFFF, 0)
    assert not builtin._central_directory_fits(eocd64 + locator + eocd)


def test_zip64_oversized_directory_without_32bit_sentinels_is_refused() -> None:
    locator = struct.pack("<4sIQI", b"PK\x06\x07", 0, 0, 1)
    non_sentinel_eocd = struct.pack("<4sHHHHIIH", b"PK\x05\x06", 0, 0, 1, 1, 100, 0, 0)

    too_many_entries = struct.pack(
        "<4sQHHIIQQQQ",
        b"PK\x06\x06",
        44,
        45,
        45,
        0,
        0,
        builtin.MAX_ZIP_ENTRIES + 1,
        builtin.MAX_ZIP_ENTRIES + 1,
        100,
        0,
    )
    assert not builtin._central_directory_fits(too_many_entries + locator + non_sentinel_eocd)

    oversized_cd = struct.pack(
        "<4sQHHIIQQQQ",
        b"PK\x06\x06",
        44,
        45,
        45,
        0,
        0,
        1,
        1,
        builtin.MAX_CENTRAL_DIRECTORY_BYTES + 1,
        0,
    )
    assert not builtin._central_directory_fits(oversized_cd + locator + non_sentinel_eocd)


def test_commentless_zip64_with_eocd_magic_in_offset_cd_is_refused_end_to_end(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    def fail_if_opened(*_args: object, **_kwargs: object) -> object:
        raise AssertionError("zipfile.ZipFile must not open a refused ZIP64 archive")

    monkeypatch.setattr(zipfile, "ZipFile", fail_if_opened)
    eocd64 = struct.pack(
        "<4sQHHIIQQQQ",
        b"PK\x06\x06",
        44,
        45,
        45,
        0,
        0,
        builtin.MAX_ZIP_ENTRIES + 1,
        builtin.MAX_ZIP_ENTRIES + 1,
        builtin.MAX_CENTRAL_DIRECTORY_BYTES + 1,
        0,
    )
    locator = struct.pack("<4sIQI", b"PK\x06\x07", 0, 0, 1)
    # Put 0x06054B50 (little-endian b"PK\x05\x06") inside 32-bit offset_cd so naive rfind hits -6.
    crafted_eocd = struct.pack("<4sHHHHIIH", b"PK\x05\x06", 0, 0, 1, 1, 100, 0x06054B50, 0)
    archive = eocd64 + locator + crafted_eocd

    assert not builtin._central_directory_fits(archive)
    assert builtin.read_docx(archive) == Document.unreadable()
    assert builtin.read_zip(archive) == Document.unreadable()


def test_a_file_asked_for_twice_is_read_once_and_a_changed_one_again() -> None:
    class Slow:
        suffixes = frozenset({".pdf"})
        reads = 0

        def read(self, data: bytes, suffix: str, until: float) -> parse.Document:
            self.reads += 1
            return parse.Document(pages=(parse.Page(1, data.decode()),))

    slow = Slow()
    backend = parse.Remembering(slow)
    assert backend.suffixes == slow.suffixes
    first = backend.read(b"first", ".pdf", 0)
    assert (backend.read(b"first", ".pdf", 0), slow.reads) == (first, 1)
    assert backend.read(b"changed", ".pdf", 0).pages[0].text == "changed"
    assert slow.reads == 2


def test_pages_are_read_in_runs_of_one_kind_and_no_run_is_long(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(docling_backend, "PART_PAGES", 2)
    scans = [False, False, False, True, False]
    parts = [(part.first, part.last, part.scan) for part in docling_backend._parts(scans)]
    assert parts == [(1, 2, False), (3, 3, False), (4, 4, True), (5, 5, False)]
    assert list(docling_backend._parts([])) == []


def test_the_pages_are_sorted_only_as_far_as_they_are_read() -> None:
    looked: list[int] = []

    def scans() -> Iterator[bool]:
        for number in range(1, 1000):
            looked.append(number)
            yield False

    next(docling_backend._parts(scans()))
    assert len(looked) == docling_backend.PART_PAGES + 1


def test_the_files_of_a_pack_share_one_time_limit(tmp_path: Path) -> None:
    deadlines: list[float] = []

    class Slow:
        suffixes = frozenset({".pdf"})

        def read(self, data: bytes, suffix: str, until: float) -> parse.Document:
            deadlines.append(until)
            time.sleep(0.05)  # a deadline of its own would be later for the second file
            return parse.Document(pages=(parse.Page(1, "text"),))

    pack = write(tmp_path, "pack.zip", zip_bytes({"a.pdf": b"a", "b.pdf": b"b"}))
    parse.parse_file(str(pack), [builtin.BuiltinBackend(extra_backends=[Slow()])])
    assert len(deadlines) == 2
    assert deadlines[0] == deadlines[1] <= time.monotonic() + parse.READ_SECONDS
