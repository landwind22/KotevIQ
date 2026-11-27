"""The built-in backend: plain text, Markdown and Word (.docx), with the standard library only.

It lets the worker contract run end to end without Docling. A Word file is a zip archive of XML,
and both layers are untrusted. The reader bounds the archive's directory and the decompressed
size of the part it reads, and its XML parser refuses any DTD. Entity expansion ("billion
laughs") and external entities both need a DTD, and a Word part never has one.
"""

from __future__ import annotations

import io
import re
import struct
import zipfile
import zlib
from dataclasses import dataclass, field
from typing import Final, NoReturn
from xml.parsers import expat

from kotev_worker.parse import MAX_PAGES, Document, Page, PageBuilder, Refusal

TEXT_SUFFIXES: Final = frozenset({".txt", ".text"})
MARKDOWN_SUFFIXES: Final = frozenset({".md", ".markdown"})
DOCX_SUFFIX: Final = ".docx"

MAX_ZIP_ENTRIES: Final = 10_000
MAX_CENTRAL_DIRECTORY_BYTES: Final = 4 << 20
MAX_XML_BYTES: Final = 64 << 20
_CHUNK: Final = 1 << 16
_CFB_MAGIC: Final = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"
_ENCRYPTED_PACKAGE: Final = "EncryptedPackage".encode("utf-16-le")
_END_OF_CENTRAL_DIRECTORY: Final = b"PK\x05\x06"
_END_RECORD_SEARCH: Final = 22 + 0xFFFF

_ATX_HEADING: Final = re.compile(r" {0,3}(#{1,6})[ \t]+")
_CODE_FENCE: Final = re.compile(r" {0,3}(`{3,}|~{3,})")


class BuiltinBackend:
    @property
    def suffixes(self) -> frozenset[str]:
        return TEXT_SUFFIXES | MARKDOWN_SUFFIXES | {DOCX_SUFFIX}

    def read(self, data: bytes, suffix: str) -> Document:
        if suffix == DOCX_SUFFIX:
            return read_docx(data)
        return read_text(data, markdown=suffix in MARKDOWN_SUFFIXES)


def read_text(data: bytes, *, markdown: bool) -> Document:
    """A form feed starts a new page. A page that is not UTF-8 is reported unreadable."""
    if data.count(b"\f") >= MAX_PAGES:
        raise Refusal("too_large")
    chunks = data.split(b"\f")
    if len(chunks) > 1 and not chunks[-1].strip():
        chunks.pop()  # a final form feed ends the last page; it does not start another
    builder = PageBuilder()
    fence: str | None = None
    for index, chunk in enumerate(chunks):
        try:
            text = chunk.decode("utf-8-sig" if index == 0 else "utf-8")
        except UnicodeDecodeError:
            builder.end_page(readable=False)
            continue
        text = text.replace("\r\n", "\n").replace("\r", "\n")
        if markdown:
            fence = _markdown_page(builder, text, fence)
        else:
            builder.body(text)
        builder.end_page()
    return Document(builder.pages())


def _markdown_page(builder: PageBuilder, text: str, fence: str | None) -> str | None:
    # shortcut: ATX headings only; Setext underlines are read as body text. Add them if real packs use them.
    for line in text.split("\n"):
        opened = _CODE_FENCE.match(line)
        heading = None if fence or opened else _ATX_HEADING.match(line)
        title = _atx_title(line[heading.end() :]) if heading else ""
        if opened:
            marker = opened.group(1)[0]
            fence = None if fence == marker else (fence or marker)
        if heading and title:
            builder.heading(len(heading.group(1)), title, line)
        else:
            builder.body(line)
    return fence


def _atx_title(rest: str) -> str:
    title = rest.strip()
    without_closing = title.rstrip("#")
    if without_closing != title and (not without_closing or without_closing[-1] in " \t"):
        return without_closing.rstrip()
    return title


def read_docx(data: bytes) -> Document:
    if data.startswith(_CFB_MAGIC):
        # Word saves a password-protected file as an encrypted package inside an OLE container.
        return Document.locked() if _ENCRYPTED_PACKAGE in data else Document.unreadable()
    if not _central_directory_fits(data):
        return Document.unreadable()
    try:
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            return _read_archive(archive)
    except (
        zipfile.BadZipFile,
        zipfile.LargeZipFile,
        zlib.error,
        struct.error,
        EOFError,
        OSError,
        ValueError,
        NotImplementedError,
        RuntimeError,
        expat.ExpatError,
        _HostileXml,
    ):
        return Document.unreadable()


def _central_directory_fits(data: bytes) -> bool:
    """Checks the archive's end record before zipfile builds one object per directory entry."""
    end = data.rfind(_END_OF_CENTRAL_DIRECTORY, max(0, len(data) - _END_RECORD_SEARCH))
    if end < 0 or len(data) - end < 22:  # noqa: PLR2004 - the fixed size of the end record
        return True  # no end record: zipfile refuses the file by itself
    entries, directory_bytes = struct.unpack_from("<HI", data, end + 10)
    return bool(entries <= MAX_ZIP_ENTRIES and directory_bytes <= MAX_CENTRAL_DIRECTORY_BYTES)


def _read_archive(archive: zipfile.ZipFile) -> Document:
    entries = archive.infolist()
    if len(entries) > MAX_ZIP_ENTRIES:
        return Document.unreadable()
    if any(entry.flag_bits & 0x1 for entry in entries):
        return Document.locked()
    # shortcut: the main part is found by its usual name, not through _rels/.rels.
    # Follow the relationship when a real tender file names it differently.
    main = next((entry for entry in entries if entry.filename == "word/document.xml"), None)
    if main is None or main.file_size > MAX_XML_BYTES:
        return Document.unreadable()
    reader = _WordText()
    # zipfile inflates no more than the declared size and then checks the CRC, so a part that
    # declares a small size and inflates to more is refused as corrupt. A test pins this down.
    with archive.open(main) as stream:
        while chunk := stream.read(_CHUNK):
            reader.feed(chunk)
    return Document(reader.finish())


_W: Final = "http://schemas.openxmlformats.org/wordprocessingml/2006/main "
_P: Final = _W + "p"
_R: Final = _W + "r"
_T: Final = _W + "t"
_TAB: Final = _W + "tab"
_BR: Final = _W + "br"
_CR: Final = _W + "cr"
_P_STYLE: Final = _W + "pStyle"
_OUTLINE_LEVEL: Final = _W + "outlineLvl"
_PAGE_BREAK_BEFORE: Final = _W + "pageBreakBefore"
_VAL: Final = _W + "val"
_TYPE: Final = _W + "type"
# Deleted and moved-away text is not part of the document a reader sees.
_HIDING: Final = frozenset({_W + "del", _W + "moveFrom"})
_OFF: Final = frozenset({"0", "false", "off"})
_OUTLINE_LEVELS: Final = {str(n): n + 1 for n in range(9)}
# shortcut: English style IDs only (Heading1..Heading9). Localised IDs need styles.xml's outline levels.
_HEADING_STYLE: Final = re.compile(r"heading([1-9])", re.IGNORECASE)


class _HostileXml(Exception):
    """The XML declares a DTD or an entity."""


def _refuse(*_: object) -> NoReturn:
    raise _HostileXml


@dataclass
class _Paragraph:
    parts: list[str] = field(default_factory=list)
    level: int | None = None
    runs: int = 0
    text: int = 0


class _WordText:
    """Streams `word/document.xml` into pages.

    shortcut: pages follow explicit page breaks only. Word's own layout breaks need a layout engine
    (Docling or LibreOffice) to count.
    """

    def __init__(self) -> None:
        self.pages = PageBuilder()
        self._stack: list[_Paragraph] = []
        self._hidden = 0
        parser = expat.ParserCreate(namespace_separator=" ")
        parser.SetParamEntityParsing(expat.XML_PARAM_ENTITY_PARSING_NEVER)
        parser.StartDoctypeDeclHandler = _refuse
        parser.EntityDeclHandler = _refuse
        parser.UnparsedEntityDeclHandler = _refuse
        parser.ExternalEntityRefHandler = _refuse
        parser.StartElementHandler = self._start
        parser.EndElementHandler = self._end
        parser.CharacterDataHandler = self._characters
        parser.buffer_text = True
        self._parser = parser

    def feed(self, chunk: bytes) -> None:
        self._parser.Parse(chunk, False)

    def finish(self) -> tuple[Page, ...]:
        self._parser.Parse(b"", True)
        self.pages.end_page()
        return self.pages.pages()

    def _start(self, name: str, attrs: dict[str, str]) -> None:
        if name == _P:
            self._stack.append(_Paragraph())
        elif name in _HIDING:
            self._hidden += 1
        elif not self._stack:
            return
        elif name == _R:
            self._stack[-1].runs += 1
        elif self._stack[-1].runs:
            self._run_child(self._stack[-1], name, attrs)
        else:
            self._paragraph_property(self._stack[-1], name, attrs)

    def _end(self, name: str) -> None:
        if name == _P and self._stack:
            self._emit(self._stack.pop())
        elif name in _HIDING:
            self._hidden -= 1
        elif self._stack and name == _R:
            self._stack[-1].runs -= 1
        elif self._stack and name == _T:
            self._stack[-1].text = max(0, self._stack[-1].text - 1)

    def _characters(self, data: str) -> None:
        if self._stack and self._stack[-1].text and not self._hidden:
            self._stack[-1].parts.append(data)

    def _run_child(self, paragraph: _Paragraph, name: str, attrs: dict[str, str]) -> None:
        if self._hidden:
            return
        if name == _T:
            paragraph.text += 1
        elif name == _TAB:
            paragraph.parts.append("\t")
        elif name == _BR and attrs.get(_TYPE) == "page":
            self._page_break(paragraph)
        elif name in (_BR, _CR):
            paragraph.parts.append("\n")

    def _paragraph_property(self, paragraph: _Paragraph, name: str, attrs: dict[str, str]) -> None:
        if name == _P_STYLE:
            match = _HEADING_STYLE.fullmatch(attrs.get(_VAL, ""))
            paragraph.level = int(match.group(1)) if match else paragraph.level
        elif name == _OUTLINE_LEVEL and paragraph.level is None:
            paragraph.level = _OUTLINE_LEVELS.get(attrs.get(_VAL, ""))
        elif name == _PAGE_BREAK_BEFORE and attrs.get(_VAL, "true") not in _OFF:
            self._page_break(paragraph)

    def _page_break(self, paragraph: _Paragraph) -> None:
        if paragraph.parts:
            self.pages.body("".join(paragraph.parts))
            paragraph.parts.clear()
        # Word ignores a break before the first content of the document.
        if self.pages.has_content():
            self.pages.end_page()

    def _emit(self, paragraph: _Paragraph) -> None:
        text = "".join(paragraph.parts)
        title = text.strip()
        if paragraph.level is not None and title:
            self.pages.heading(paragraph.level, title, text)
        else:
            self.pages.body(text)
