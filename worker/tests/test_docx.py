"""The Word writer: every accepted insertion shows in Word's review pane (FR-36)."""

from __future__ import annotations

import io
import xml.etree.ElementTree as ET
import zipfile
from datetime import UTC, datetime, timedelta, timezone

import pytest
from support import W_NS

from kotev_worker import builtin
from kotev_worker.docx import Insertion, Paragraph, Run, clean_xml_text, write_docx

W = f"{{{W_NS}}}"
ALICE = Insertion("Alice Doe", datetime(2026, 11, 26, 9, 30, tzinfo=UTC))
BOB = Insertion("Bob <QA> & Co", datetime(2026, 11, 26, 12, 0, tzinfo=timezone(timedelta(hours=3))))


def document_xml(docx: bytes) -> ET.Element:
    with zipfile.ZipFile(io.BytesIO(docx)) as archive:
        return ET.fromstring(archive.read("word/document.xml"))


def run_text(element: ET.Element) -> str:
    return "".join(t.text or "" for t in element.iter(f"{W}t"))


def test_fr_36_every_insertion_is_a_tracked_insertion_with_author_and_date() -> None:
    docx = write_docx(
        [
            Paragraph((Run("The contractor shall "), Run("supply and ", ALICE), Run("install the works."))),
            Paragraph((Run("A new clause.", BOB),)),
        ]
    )
    root = document_xml(docx)
    insertions = list(root.iter(f"{W}ins"))
    tracked_runs = [ins for ins in insertions if ins.find(f"{W}r") is not None]
    assert [(ins.get(f"{W}author"), ins.get(f"{W}date"), run_text(ins)) for ins in tracked_runs] == [
        ("Alice Doe", "2026-11-26T09:30:00Z", "supply and "),
        ("Bob <QA> & Co", "2026-11-26T09:00:00Z", "A new clause."),
    ]
    ids = [ins.get(f"{W}id") for ins in insertions]
    assert len(ids) == len(set(ids)), "revision ids are unique"


def test_fr_36_original_text_is_not_marked_as_inserted() -> None:
    root = document_xml(write_docx([Paragraph((Run("original"), Run("added", ALICE)))]))
    paragraph = root.find(f"{W}body/{W}p")
    assert paragraph is not None
    plain = [run_text(run) for run in paragraph.findall(f"{W}r")]
    assert plain == ["original"]
    assert paragraph.find(f"{W}pPr") is None, "the paragraph mark is original too"


def test_fr_36_a_wholly_new_paragraph_has_its_mark_inserted_too() -> None:
    root = document_xml(write_docx([Paragraph((Run("all new", ALICE),))]))
    mark = root.find(f"{W}body/{W}p/{W}pPr/{W}rPr/{W}ins")
    assert mark is not None
    assert mark.get(f"{W}author") == "Alice Doe"


def test_hostile_text_is_escaped_and_forbidden_characters_are_dropped() -> None:
    hostile = '</w:t></w:r><w:r><w:t>injected</w:t>&amp; "q" \x00\x0b\x1f\ud800￾ ]]> <!-- -->'
    root = document_xml(write_docx([Paragraph((Run(hostile, ALICE),))]))
    assert run_text(root) == '</w:t></w:r><w:r><w:t>injected</w:t>&amp; "q"  ]]> <!-- -->'
    assert len(list(root.iter(f"{W}r"))) == 1, "no markup was injected"


def test_tabs_and_line_breaks_become_word_elements() -> None:
    root = document_xml(write_docx([Paragraph((Run("a\tb\r\nc"),))]))
    run = root.find(f"{W}body/{W}p/{W}r")
    assert run is not None
    assert [child.tag.removeprefix(W) for child in run] == ["t", "tab", "t", "br", "t"]


def test_the_built_in_reader_reads_back_what_the_writer_wrote() -> None:
    docx = write_docx([Paragraph((Run("Scope: "), Run("supply", ALICE))), Paragraph((Run("Price\tfixed"),))])
    pages = builtin.read_docx(docx).pages
    assert [page.text for page in pages] == ["Scope: supply\nPrice\tfixed"]


def test_the_same_paragraphs_give_the_same_bytes() -> None:
    paragraphs = [Paragraph((Run("x", ALICE),))]
    assert write_docx(paragraphs) == write_docx(paragraphs)


@pytest.mark.parametrize(
    ("author", "at"),
    [
        ("", datetime(2026, 1, 1, tzinfo=UTC)),
        ("\x00 ", datetime(2026, 1, 1, tzinfo=UTC)),
        ("A", datetime(2026, 1, 1)),
    ],
    ids=["empty-author", "invisible-author", "naive-date"],
)
def test_an_insertion_needs_an_author_and_a_zoned_date(author: str, at: datetime) -> None:
    with pytest.raises(ValueError, match=r"^an insertion"):
        Insertion(author, at)


def test_clean_xml_text_keeps_every_allowed_character() -> None:
    allowed = "\t\n\r Aé€퟿�\U0001f600\U0010ffff"
    assert clean_xml_text(allowed) == allowed
