"""The built-in backend: plain text, Markdown and Word (.docx), with the standard library only.

It lets the worker contract run end to end without Docling. A Word file is a zip archive of XML,
and both layers are untrusted. The reader bounds the archive's directory and the decompressed
size of the part it reads, and its XML parser refuses any DTD. Entity expansion ("billion
laughs") and external entities both need a DTD, and a Word part never has one.
"""

from __future__ import annotations

import io
import math
import posixpath
import re
import struct
import zipfile
import zlib
from collections.abc import Sequence
from dataclasses import dataclass, field
from typing import Final, NoReturn
from xml.parsers import expat

from kotev_worker.parse import (
    MAX_HEADING_CHARS,
    MAX_PAGES,
    Backend,
    Document,
    OcrProvenance,
    Page,
    PageBuilder,
    Refusal,
    margin_lines,
)

TEXT_SUFFIXES: Final = frozenset({".txt", ".text"})
MARKDOWN_SUFFIXES: Final = frozenset({".md", ".markdown"})
DOCX_SUFFIX: Final = ".docx"
ZIP_SUFFIX: Final = ".zip"

MAX_ZIP_ENTRIES: Final = 10_000
MAX_CENTRAL_DIRECTORY_BYTES: Final = 4 << 20
MAX_ZIP_PACK_BYTES: Final = 64 << 20
MAX_XML_BYTES: Final = 64 << 20
# A header or footer holds a few lines and perhaps a drawing. Each section of a file can have six.
MAX_MARGIN_XML_BYTES: Final = 4 << 20
# Word nests a few dozen elements at most, even with tables in tables and text boxes. Each open
# element holds parser state, so a small file of unclosed elements would otherwise fill memory.
MAX_XML_DEPTH: Final = 256
_CHUNK: Final = 1 << 16
# The two methods that Word and the usual zip tools write. Many Python versions inflate a part that was packed
# with another one whole, however little of it is read.
_ZIP_METHODS: Final = frozenset({zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED})
_CFB_MAGIC: Final = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"
_ENCRYPTED_PACKAGE: Final = "EncryptedPackage".encode("utf-16-le")
_END_OF_CENTRAL_DIRECTORY: Final = b"PK\x05\x06"
_ZIP64_EOCD_LOCATOR: Final = b"PK\x06\x07"
_ZIP64_EOCD: Final = b"PK\x06\x06"
_ZIP64_ENTRIES_SENTINEL: Final = 0xFFFF
_ZIP64_SIZE_SENTINEL: Final = 0xFFFFFFFF
_END_RECORD_SEARCH: Final = 22 + 0xFFFF

# What zipfile raises for an archive that is damaged or uses a feature it does not know.
_DAMAGE: Final = (
    zipfile.BadZipFile,
    zipfile.LargeZipFile,
    zlib.error,
    struct.error,
    EOFError,
    OSError,
    ValueError,
    NotImplementedError,
    RuntimeError,
)

_ATX_HEADING: Final = re.compile(r" {0,3}(#{1,6})[ \t]+")
_CODE_FENCE: Final = re.compile(r" {0,3}(`{3,}|~{3,})")


@dataclass
class _ByteBudget:
    limit: int
    used: int = 0

    def consume(self, count: int) -> None:
        self.used += count
        if self.used > self.limit:
            raise Refusal("too_large")

    @property
    def remaining(self) -> int:
        return max(0, self.limit - self.used)


class BuiltinBackend:
    def __init__(self, extra_backends: Sequence[Backend] = ()) -> None:
        self._extra_backends = tuple(extra_backends)

    @property
    def suffixes(self) -> frozenset[str]:
        return TEXT_SUFFIXES | MARKDOWN_SUFFIXES | {DOCX_SUFFIX, ZIP_SUFFIX}

    def read(self, data: bytes, suffix: str, until: float) -> Document:
        if suffix == DOCX_SUFFIX:
            return read_docx(data)
        if suffix == ZIP_SUFFIX:
            return read_zip(data, extra_backends=self._extra_backends, until=until)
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


def read_zip(data: bytes, *, extra_backends: Sequence[Backend] = (), until: float = math.inf) -> Document:
    """Reads a tender ZIP pack containing text, Markdown, .docx, or extra-backend files (FR-01)."""
    if not _central_directory_fits(data):
        return Document.unreadable()
    try:
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            return _read_pack_archive(archive, extra_backends, until)
    except Refusal:
        raise
    except _DAMAGE:
        return Document.unreadable()


def _safe_pack_member(name: str) -> str | None:
    if not name or name.endswith("/") or name.startswith(("/", "\\")) or "\\" in name:
        return None
    parts = [part for part in name.split("/") if part]
    if not parts or any(part in {".", ".."} or part.startswith(".") or part == "__MACOSX" for part in parts):
        return None
    return "/".join(parts)


def _read_pack_archive(archive: zipfile.ZipFile, extra_backends: Sequence[Backend], until: float) -> Document:
    entries = archive.infolist()
    if len(entries) > MAX_ZIP_ENTRIES:
        return Document.unreadable()
    if any(entry.flag_bits & 0x1 for entry in entries):
        return Document.locked()
    extra_suffixes = frozenset().union(*(backend.suffixes for backend in extra_backends))
    supported = TEXT_SUFFIXES | MARKDOWN_SUFFIXES | {DOCX_SUFFIX} | extra_suffixes
    selected: list[tuple[str, str, zipfile.ZipInfo]] = []
    for entry in entries:
        clean = _safe_pack_member(entry.filename)
        if clean is None:
            continue
        dot = clean.rfind(".")
        suffix = clean[dot:].lower() if dot > clean.rfind("/") else ""
        if suffix in supported:
            selected.append((clean, suffix, entry))
    if not selected or any(entry.compress_type not in _ZIP_METHODS for _, _, entry in selected):
        return Document.unreadable()
    # A page is known by the name of its document, as far as the schema has room for it. Two documents with
    # one name would pass as one, and an organisation named in the first would seem to be named in both.
    if len({clean[:MAX_HEADING_CHARS] for clean, _, _ in selected}) < len(selected):
        return Document.unreadable()
    selected.sort(key=lambda item: item[0])
    return _collect_pack_pages(archive, selected, extra_backends, until)


def _collect_pack_pages(
    archive: zipfile.ZipFile,
    selected: list[tuple[str, str, zipfile.ZipInfo]],
    extra_backends: Sequence[Backend],
    until: float,
) -> Document:
    pages: list[Page] = []
    member_provenance: list[OcrProvenance] = []
    budget = _ByteBudget(limit=MAX_ZIP_PACK_BYTES)
    for clean, suffix, entry in selected:
        if entry.file_size > budget.remaining:
            raise Refusal("too_large")
        with archive.open(entry) as stream:
            raw = stream.read(budget.remaining + 1)
        if len(raw) > entry.file_size or len(raw) > budget.remaining:
            raise Refusal("too_large")
        budget.consume(len(raw))
        doc = _read_pack_member(raw, suffix, budget, extra_backends, until)
        if doc.password_protected:
            return Document.locked()
        for page in doc.pages:
            if len(pages) >= MAX_PAGES:
                raise Refusal("too_large")
            pages.append(
                Page(
                    number=len(pages) + 1,
                    text=page.text,
                    heading_path=(clean, *page.heading_path),
                    scanned=page.scanned,
                    ocr_used=page.ocr_used,
                    ocr_confidence=page.ocr_confidence,
                    page_kind=page.page_kind,
                    blocks=page.blocks,
                )
            )
        if doc.ocr_provenance is not None:
            member_provenance.append(doc.ocr_provenance)
    # Without margins, because nothing would tell which document of the pack each line belongs to.
    if not pages:
        return Document.unreadable()
    provenance = _merge_ocr_provenance(member_provenance)
    return Document(
        tuple(pages),
        ocr_confidence=provenance.mean_confidence if provenance is not None else None,
        ocr_provenance=provenance,
    )


def _merge_ocr_provenance(items: Sequence[OcrProvenance]) -> OcrProvenance | None:
    if not items:
        return None
    ocr_items = [item for item in items if item.pages_ocr > 0]
    pages_ocr = sum(item.pages_ocr for item in ocr_items)
    engine = ocr_items[0].engine if ocr_items else items[0].engine
    manifest_hashes = {item.model_manifest_sha256 for item in items if item.model_manifest_sha256 is not None}
    manifest_sha = next(iter(manifest_hashes)) if len(manifest_hashes) == 1 else None
    languages = tuple(dict.fromkeys(lang for item in ocr_items for lang in item.languages))
    weighted = [
        (item.mean_confidence, item.pages_ocr) for item in ocr_items if item.mean_confidence is not None
    ]
    mean_conf = (
        round(sum(score * weight for score, weight in weighted) / sum(weight for _, weight in weighted))
        if weighted
        else None
    )
    mins = [item.min_confidence for item in ocr_items if item.min_confidence is not None]
    min_conf = min(mins) if mins else None
    return OcrProvenance(
        engine=engine,
        model_manifest_sha256=manifest_sha,
        languages=languages,
        pages_ocr=pages_ocr,
        mean_confidence=mean_conf,
        min_confidence=min_conf,
    )


def _read_pack_member(
    raw: bytes,
    suffix: str,
    budget: _ByteBudget,
    extra_backends: Sequence[Backend],
    until: float,
) -> Document:
    if suffix == DOCX_SUFFIX:
        return read_docx(raw, budget=budget)
    if suffix in TEXT_SUFFIXES | MARKDOWN_SUFFIXES:
        return read_text(raw, markdown=suffix in MARKDOWN_SUFFIXES)
    for backend in extra_backends:
        if suffix in backend.suffixes:
            return backend.read(raw, suffix, until)
    return Document.unreadable()


def read_docx(data: bytes, *, budget: _ByteBudget | None = None) -> Document:
    if data.startswith(_CFB_MAGIC):
        # Word saves a password-protected file as an encrypted package inside an OLE container.
        return Document.locked() if _ENCRYPTED_PACKAGE in data else Document.unreadable()
    if not _central_directory_fits(data):
        return Document.unreadable()
    try:
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            return _read_archive(archive, budget=budget)
    except Refusal:
        raise
    except (*_DAMAGE, expat.ExpatError, _HostileXml):
        return Document.unreadable()


def _central_directory_fits(data: bytes) -> bool:
    """Checks both standard and ZIP64 end records before zipfile allocates directory entries."""
    if len(data) >= 22 and data[-22:-18] == _END_OF_CENTRAL_DIRECTORY and data[-2:] == b"\x00\x00":  # noqa: PLR2004
        end = len(data) - 22
    else:
        end = data.rfind(_END_OF_CENTRAL_DIRECTORY, max(0, len(data) - _END_RECORD_SEARCH))
    if end < 0 or len(data) - end < 22:  # noqa: PLR2004 - the fixed size of the end record
        return False
    entries, directory_bytes = struct.unpack_from("<HI", data, end + 10)
    locator = end - 20
    if locator >= 0 and data[locator : locator + 4] == _ZIP64_EOCD_LOCATOR:
        eocd64_offset = struct.unpack_from("<Q", data, locator + 8)[0]
        if eocd64_offset + 56 > locator or data[eocd64_offset : eocd64_offset + 4] != _ZIP64_EOCD:
            return False
        entries64, directory_bytes64 = struct.unpack_from("<QQ", data, eocd64_offset + 32)
        if entries64 > MAX_ZIP_ENTRIES or directory_bytes64 > MAX_CENTRAL_DIRECTORY_BYTES:
            return False
        entries_ok = entries == _ZIP64_ENTRIES_SENTINEL or entries <= MAX_ZIP_ENTRIES
        size_ok = directory_bytes == _ZIP64_SIZE_SENTINEL or directory_bytes <= MAX_CENTRAL_DIRECTORY_BYTES
        return bool(entries_ok and size_ok)
    if entries == _ZIP64_ENTRIES_SENTINEL or directory_bytes == _ZIP64_SIZE_SENTINEL:
        return False
    return bool(entries <= MAX_ZIP_ENTRIES and directory_bytes <= MAX_CENTRAL_DIRECTORY_BYTES)


def _read_archive(archive: zipfile.ZipFile, *, budget: _ByteBudget | None = None) -> Document:
    entries = archive.infolist()
    if len(entries) > MAX_ZIP_ENTRIES:
        return Document.unreadable()
    if any(entry.flag_bits & 0x1 for entry in entries):
        return Document.locked()
    # shortcut: the main part is found by its usual name, not through _rels/.rels.
    # Follow the relationship when a real tender file names it differently.
    main = next((entry for entry in entries if entry.filename == "word/document.xml"), None)
    if main is None or main.compress_type not in _ZIP_METHODS or main.file_size > MAX_XML_BYTES:
        return Document.unreadable()
    if budget is not None and main.file_size > budget.remaining:
        raise Refusal("too_large")
    reader = _WordText()
    # zipfile inflates no more than the declared size and then checks the CRC, so a part that
    # declares a small size and inflates to more is refused as corrupt. A test pins this down.
    with archive.open(main) as stream:
        while chunk := stream.read(_CHUNK):
            if budget is not None:
                budget.consume(len(chunk))
            reader.feed(chunk)
    reader.end()
    # A pack keeps no margins, so its documents spend nothing of the budget on them.
    margins = _read_margins(archive, entries, reader.sections) if budget is None else ""
    return Document(reader.pages.pages(), margins=margins)


def _read_margins(
    archive: zipfile.ZipFile,
    entries: Sequence[zipfile.ZipInfo],
    sections: _Sections,
) -> str:
    """The words of the headers and footers that Word shows. A damaged one is left out, not the document."""
    by_name = {entry.filename: entry for entry in entries}
    settings, relationships = _Settings(), _Relationships()
    _read_small_part(archive, by_name.get("word/settings.xml"), settings)
    _read_small_part(archive, by_name.get("word/_rels/document.xml.rels"), relationships)
    shown = sections.shown | (sections.on_even_pages if settings.even_pages_differ else set())
    names = {relationships.parts.get(part) for part in shown}
    texts: list[str] = []
    room = MAX_MARGIN_XML_BYTES
    for entry in entries:
        if entry.filename not in names or entry.compress_type not in _ZIP_METHODS or entry.file_size > room:
            continue
        room -= entry.file_size
        reader = _WordText()
        if _read_small_part(archive, entry, reader):
            texts.append("\n".join(page.text or "" for page in reader.pages.pages()))
    return margin_lines(texts)


def _read_small_part(archive: zipfile.ZipFile, entry: zipfile.ZipInfo | None, reader: _Part) -> bool:
    """Whether there is such a part and it could be read to its end."""
    if entry is None or entry.compress_type not in _ZIP_METHODS or entry.file_size > MAX_MARGIN_XML_BYTES:
        return False
    try:
        with archive.open(entry) as stream:
            # In pieces, because one read inflates a part whole even when it declares a small size.
            while chunk := stream.read(_CHUNK):
                reader.feed(chunk)
        reader.end()
    except (*_DAMAGE, expat.ExpatError, _HostileXml, Refusal):
        return False
    return True


_W: Final = "http://schemas.openxmlformats.org/wordprocessingml/2006/main "
_P: Final = _W + "p"
_TR: Final = _W + "tr"
_TC: Final = _W + "tc"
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
_SECTION: Final = _W + "sectPr"
# What the section was before a tracked change.
_FORMER_SECTION: Final = _W + "sectPrChange"
_MARGIN_REFERENCES: Final = frozenset({_W + "headerReference", _W + "footerReference"})
_PAGE_KINDS: Final = frozenset({"default", "first", "even"})
_FIRST_PAGE_DIFFERS: Final = _W + "titlePg"
_EVEN_PAGES_DIFFER: Final = _W + "evenAndOddHeaders"
_REFERENCE_ID: Final = "http://schemas.openxmlformats.org/officeDocument/2006/relationships id"
_RELATIONSHIP: Final = "http://schemas.openxmlformats.org/package/2006/relationships Relationship"
# Deleted and moved-away text is not part of the document a reader sees.
_HIDING: Final = frozenset({_W + "del", _W + "moveFrom"})
_OFF: Final = frozenset({"0", "false", "off"})
_OUTLINE_LEVELS: Final = {str(n): n + 1 for n in range(9)}
# shortcut: English style IDs only (Heading1..Heading9). Localised IDs need styles.xml's outline levels.
_HEADING_STYLE: Final = re.compile(r"heading([1-9])", re.IGNORECASE)


class _HostileXml(Exception):
    """The XML declares a DTD or an entity, or nests deeper than any Word document."""


def _refuse(*_: object) -> NoReturn:
    raise _HostileXml


@dataclass
class _Paragraph:
    parts: list[str] = field(default_factory=list)
    level: int | None = None
    runs: int = 0
    text: int = 0


@dataclass
class _Row:
    """A table row being read: the paragraphs of each cell, as (heading level, text)."""

    cells: list[list[tuple[int | None, str]]] = field(default_factory=list)


class _Part:
    """Streams one XML part of a Word file, element by element."""

    def __init__(self) -> None:
        self._depth = 0
        parser = expat.ParserCreate(namespace_separator=" ")
        parser.SetParamEntityParsing(expat.XML_PARAM_ENTITY_PARSING_NEVER)
        parser.StartDoctypeDeclHandler = _refuse
        parser.EntityDeclHandler = _refuse
        parser.UnparsedEntityDeclHandler = _refuse
        parser.ExternalEntityRefHandler = _refuse
        parser.StartElementHandler = self._start
        parser.EndElementHandler = self._end
        self._parser = parser

    def feed(self, chunk: bytes) -> None:
        self._parser.Parse(chunk, False)

    def end(self) -> None:
        self._parser.Parse(b"", True)

    def _start(self, name: str, attrs: dict[str, str]) -> None:
        self._depth += 1
        if self._depth > MAX_XML_DEPTH:
            raise _HostileXml
        self._open(name, attrs)

    def _end(self, name: str) -> None:
        self._depth -= 1
        self._close(name)

    def _open(self, name: str, attrs: dict[str, str]) -> None:
        raise NotImplementedError

    def _close(self, name: str) -> None:
        """Most parts say all they have to say when an element opens."""


class _Settings(_Part):
    even_pages_differ = False

    def _open(self, name: str, attrs: dict[str, str]) -> None:
        if name == _EVEN_PAGES_DIFFER:
            self.even_pages_differ = attrs.get(_VAL, "true") not in _OFF


class _Relationships(_Part):
    """The name in the archive of each part that `word/document.xml` refers to by an ID."""

    def __init__(self) -> None:
        super().__init__()
        self.parts: dict[str, str] = {}

    def _open(self, name: str, attrs: dict[str, str]) -> None:
        if name == _RELATIONSHIP:
            target = posixpath.join("word", attrs.get("Target", ""))
            self.parts[attrs.get("Id", "")] = posixpath.normpath(target).lstrip("/")


class _Sections:
    """The IDs of the headers and footers that Word shows. A file also keeps others: those of a first page
    that no longer differs, and those that nothing refers to."""

    def __init__(self) -> None:
        self.shown: set[str] = set()
        self.on_even_pages: set[str] = set()
        # A section without a reference of its own takes the one of the section before it.
        self._in_effect: dict[tuple[str, str], str] = {}
        self._first_page_differs = False
        self._former = 0

    def open(self, name: str, attrs: dict[str, str]) -> None:
        if name == _FORMER_SECTION:
            self._former += 1
        elif self._former:
            return
        elif name == _SECTION:
            self._first_page_differs = False
        elif name == _FIRST_PAGE_DIFFERS:
            self._first_page_differs = attrs.get(_VAL, "true") not in _OFF
        elif name in _MARGIN_REFERENCES and (page := attrs.get(_TYPE, "default")) in _PAGE_KINDS:
            self._in_effect[name, page] = attrs.get(_REFERENCE_ID, "")

    def close(self, name: str) -> None:
        if name == _FORMER_SECTION:
            self._former -= 1
        elif name == _SECTION and not self._former:
            for (_, page), part in self._in_effect.items():
                if page == "even":
                    self.on_even_pages.add(part)
                elif page == "default" or self._first_page_differs:
                    self.shown.add(part)
            # Each one is a part of the archive, and the number of those is limited.
            if len(self.shown) + len(self.on_even_pages) > MAX_ZIP_ENTRIES:
                raise _HostileXml


class _WordText(_Part):
    """Streams `word/document.xml`, or a page header or footer, into pages.

    shortcut: pages follow explicit page breaks only. Word's own layout breaks need a layout engine
    (Docling or LibreOffice) to count.
    """

    def __init__(self) -> None:
        super().__init__()
        self.pages = PageBuilder()
        self.sections = _Sections()
        self._stack: list[_Paragraph] = []
        self._rows: list[_Row] = []
        self._hidden = 0
        self._parser.CharacterDataHandler = self._characters
        self._parser.buffer_text = True

    def end(self) -> None:
        super().end()
        self.pages.end_page()

    def _open(self, name: str, attrs: dict[str, str]) -> None:
        self.sections.open(name, attrs)
        if name == _P:
            self._stack.append(_Paragraph())
        elif name == _TR:
            self._rows.append(_Row())
        elif name == _TC and self._rows:
            self._rows[-1].cells.append([])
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

    def _close(self, name: str) -> None:
        self.sections.close(name)
        if name == _P and self._stack:
            paragraph = self._stack.pop()
            self._deliver(paragraph.level, "".join(paragraph.parts))
        elif name == _TR and self._rows:
            self._end_row(self._rows.pop())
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
        if self._rows:
            # Word keeps a table row on one page, so a break inside a cell only separates words.
            paragraph.parts.append("\n")
            return
        if paragraph.parts:
            self.pages.body("".join(paragraph.parts))
            paragraph.parts.clear()
        # Word ignores a break before the first content of the document.
        if self.pages.has_content():
            self.pages.end_page()

    def _deliver(self, level: int | None, text: str) -> None:
        """A paragraph inside a table cell waits for its row; any other goes to the page."""
        if not self._rows:
            self._emit(level, text)
            return
        row = self._rows[-1]
        if not row.cells:
            row.cells.append([])
        row.cells[-1].append((level, text))

    def _end_row(self, row: _Row) -> None:
        """A row of two or more cells is one line, cells two spaces apart, the way a PDF's text
        sets out a returnable-documents table. A one-cell row is a box around text: each of its
        paragraphs stays a line of its own."""
        # Whitespace inside a cell becomes one space, so it never reads as a cell boundary.
        cells = [" ".join(" ".join(text for _, text in cell).split()) for cell in row.cells]
        filled = [cell for cell in cells if cell]
        if len(filled) >= 2:  # noqa: PLR2004 - a row of cells, not a box
            self._deliver(None, "  ".join(filled))
            return
        for cell in row.cells:
            for level, text in cell:
                self._deliver(level, text)

    def _emit(self, level: int | None, text: str) -> None:
        title = text.strip()
        if level is not None and title:
            self.pages.heading(level, title, text)
        else:
            self.pages.body(text)
