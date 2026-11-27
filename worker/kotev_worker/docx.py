"""Writes a Word document in which every accepted insertion is a tracked change (FR-36).

Each inserted run sits in a `w:ins` element with its author and date, so Word lists every change
in its review pane and a reviewer can accept or reject each one. All text is untrusted: it is
escaped, and characters XML 1.0 forbids are dropped, so no input can break or extend the markup.
"""

from __future__ import annotations

import io
import itertools
import re
import zipfile
from collections.abc import Iterator, Sequence
from dataclasses import dataclass
from datetime import UTC, datetime
from typing import Final

_W_NS: Final = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
_XML_DECLARATION: Final = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
_CONTENT_TYPES: Final = (
    _XML_DECLARATION
    + '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
    + '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
    + '<Default Extension="xml" ContentType="application/xml"/>'
    + '<Override PartName="/word/document.xml" '
    + 'ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
    + "</Types>"
)
_PACKAGE_RELATIONSHIPS: Final = (
    _XML_DECLARATION
    + '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
    + '<Relationship Id="rId1" '
    + 'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" '
    + 'Target="word/document.xml"/>'
    + "</Relationships>"
)
# A fixed timestamp makes the same paragraphs produce the same bytes.
_ZIP_TIME: Final = (1980, 1, 1, 0, 0, 0)
_NOT_XML_CHAR: Final = re.compile("[^\t\n\r\x20-퟿-�\U00010000-\U0010ffff]")


def clean_xml_text(text: str) -> str:
    """Drops every character XML 1.0 forbids, lone surrogates included."""
    return _NOT_XML_CHAR.sub("", text)


@dataclass(frozen=True)
class Insertion:
    """Who accepted an insertion, and when."""

    author: str
    at: datetime

    def __post_init__(self) -> None:
        if not clean_xml_text(self.author).strip():
            raise ValueError("an insertion needs an author")
        if self.at.utcoffset() is None:
            raise ValueError("an insertion date needs a time zone")


@dataclass(frozen=True)
class Run:
    text: str
    inserted: Insertion | None = None


@dataclass(frozen=True)
class Paragraph:
    runs: tuple[Run, ...]


def write_docx(paragraphs: Sequence[Paragraph]) -> bytes:
    """Returns the bytes of a .docx file holding these paragraphs."""
    ids = itertools.count(1)
    body = "".join(_paragraph_xml(paragraph, ids) for paragraph in paragraphs)
    document = f'{_XML_DECLARATION}<w:document xmlns:w="{_W_NS}"><w:body>{body}</w:body></w:document>'
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as archive:
        for name, content in (
            ("[Content_Types].xml", _CONTENT_TYPES),
            ("_rels/.rels", _PACKAGE_RELATIONSHIPS),
            ("word/document.xml", document),
        ):
            entry = zipfile.ZipInfo(name, date_time=_ZIP_TIME)
            entry.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(entry, content.encode("utf-8"))
    return buffer.getvalue()


def _paragraph_xml(paragraph: Paragraph, ids: Iterator[int]) -> str:
    inserted = [run.inserted for run in paragraph.runs if run.inserted is not None]
    mark = ""
    if paragraph.runs and len(inserted) == len(paragraph.runs):
        # A wholly new paragraph has its mark inserted too, so rejecting it leaves no empty line.
        mark = f"<w:pPr><w:rPr><w:ins {_revision(inserted[0], next(ids))}/></w:rPr></w:pPr>"
    runs = "".join(_tracked_run(run, ids) for run in paragraph.runs)
    return f"<w:p>{mark}{runs}</w:p>"


def _tracked_run(run: Run, ids: Iterator[int]) -> str:
    xml = _run_xml(run.text)
    if run.inserted is None:
        return xml
    return f"<w:ins {_revision(run.inserted, next(ids))}>{xml}</w:ins>"


def _run_xml(text: str) -> str:
    pieces: list[str] = []
    lines = clean_xml_text(text).replace("\r\n", "\n").replace("\r", "\n").split("\n")
    for line_index, line in enumerate(lines):
        if line_index:
            pieces.append("<w:br/>")
        for tab_index, segment in enumerate(line.split("\t")):
            if tab_index:
                pieces.append("<w:tab/>")
            if segment:
                pieces.append(f'<w:t xml:space="preserve">{_escape(segment)}</w:t>')
    return f"<w:r>{''.join(pieces)}</w:r>"


def _revision(insertion: Insertion, revision_id: int) -> str:
    date = insertion.at.astimezone(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")
    return f'w:id="{revision_id}" w:author="{_escape(insertion.author)}" w:date="{date}"'


def _escape(text: str) -> str:
    cleaned = clean_xml_text(text)
    return cleaned.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;").replace('"', "&quot;")
