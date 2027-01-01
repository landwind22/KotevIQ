"""Turns one file into pages of text through the first backend that reads its type.

Every file is untrusted. The worker reads at most `MAX_FILE_BYTES`, hashes exactly the bytes it
parses, and bounds every result to the limits in `worker/schema/parse.result.json`. A backend
reports an unreadable or password-protected file in the `Document` it returns instead of raising.
"""

from __future__ import annotations

import hashlib
import os
import stat
import time
from collections.abc import Iterable, Sequence
from dataclasses import dataclass
from pathlib import PurePath
from typing import Final, Literal, Protocol, TypedDict

MAX_FILE_BYTES: Final = 256 << 20
MAX_PAGES: Final = 20_000
# The app waits 30 minutes for a file. A backend starts nothing long after this many seconds, and what is
# left over counts as unreadable. A ZIP pack has one such limit for all the files in it.
READ_SECONDS: Final = 25 * 60
MAX_PAGE_CHARS: Final = 2_000_000
MAX_HEADING_DEPTH: Final = 32
MAX_HEADING_CHARS: Final = 1_000
MAX_MARGIN_CHARS: Final = 20_000
MAX_PAGE_BLOCKS: Final = 2_000
MIN_CROP_WIDTH: Final = 64
MAX_CROP_WIDTH: Final = 1_600
DEFAULT_CROP_WIDTH: Final = 960
MAX_CROP_HEIGHT: Final = 2_400
MAX_CROP_PNG_BYTES: Final = 2 << 20
MAX_CROP_BASE64_CHARS: Final = 2_800_000

Reason = Literal["unsupported_format", "unreadable", "password_protected", "too_large", "file_not_found"]
PageKind = Literal["native", "scan", "garbled_text", "image"]
BlockKind = Literal["title", "heading", "paragraph", "list_item", "table"]
NormalizedBbox = tuple[float, float, float, float]


@dataclass(frozen=True)
class BlockMeta:
    kind: BlockKind = "paragraph"
    bbox: NormalizedBbox | None = None
    confidence: int | None = None


@dataclass(frozen=True)
class PageBlock:
    kind: BlockKind
    char_start: int
    char_end: int
    bbox: NormalizedBbox | None = None
    confidence: int | None = None


@dataclass(frozen=True)
class OcrProvenance:
    engine: str
    model_manifest_sha256: str | None
    languages: tuple[str, ...]
    pages_ocr: int
    mean_confidence: int | None
    min_confidence: int | None


class Refusal(Exception):
    """Why the worker returns no result. The reason is a fixed word, never file content."""

    def __init__(self, reason: Reason) -> None:
        super().__init__(reason)
        self.reason: Reason = reason


@dataclass(frozen=True)
class Page:
    number: int
    text: str | None  # None: the page could not be read
    heading_path: tuple[str, ...] = ()
    scanned: bool = False
    ocr_used: bool = False
    ocr_confidence: int | None = None
    page_kind: PageKind = "native"
    blocks: tuple[PageBlock, ...] = ()


@dataclass(frozen=True)
class Document:
    pages: tuple[Page, ...]
    password_protected: bool = False
    ocr_confidence: int | None = None
    # The words of the page headers and footers. They say whose document it is, and no page holds them.
    margins: str = ""
    ocr_provenance: OcrProvenance | None = None

    @classmethod
    def unreadable(cls) -> Document:
        """A file that cannot be opened at all counts as one unreadable page."""
        return cls(pages=(Page(1, None),))

    @classmethod
    def locked(cls) -> Document:
        return cls(pages=(), password_protected=True)


def margin_lines(parts: Iterable[str]) -> str:
    """Each page header or footer once, as far as the schema has room.

    An empty line stands between two of them, so that no name is read out of the end of one and the start of
    the next.
    """
    lines = ([" ".join(line.split()) for line in part.splitlines()] for part in parts)
    texts = ("\n".join(line for line in part if line) for part in lines)
    text = "\n\n".join(dict.fromkeys(text for text in texts if text))
    if len(text) <= MAX_MARGIN_CHARS:
        return text
    # A part of a word could read as a name, so the last word is there as a whole or not at all.
    kept = text[: MAX_MARGIN_CHARS + 1]
    return kept[: max(kept.rfind(" "), kept.rfind("\n"), 0)].rstrip()


class Backend(Protocol):
    @property
    def suffixes(self) -> frozenset[str]: ...

    def read(self, data: bytes, suffix: str, until: float) -> Document:
        """Reads until `time.monotonic()` passes `until`."""
        ...


class Remembering:
    """Keeps what `backend` made of the last file.

    The app asks for `preflight` and then for `parse` of the same file, and a long PDF takes minutes.
    """

    def __init__(self, backend: Backend) -> None:
        self._backend = backend
        self._last: tuple[bytes, str, Document] | None = None

    @property
    def suffixes(self) -> frozenset[str]:
        return self._backend.suffixes

    def read(self, data: bytes, suffix: str, until: float) -> Document:
        digest = hashlib.sha256(data).digest()
        if self._last is not None and self._last[:2] == (digest, suffix):
            return self._last[2]
        self._last = None
        document = self._backend.read(data, suffix, until)
        self._last = (digest, suffix, document)
        return document

    def forget(self) -> None:
        self._last = None


class PageBuilder:
    """Collects pages, character-indexed blocks, and the heading path where body text starts."""

    def __init__(self) -> None:
        self._pages: list[Page] = []
        self._parts: list[str] = []
        self._cursor = 0
        self._blocks: list[PageBlock] = []
        self._headings: list[tuple[int, str]] = []
        self._path: tuple[str, ...] | None = None

    def heading(
        self,
        level: int,
        title: str,
        raw: str,
        *,
        meta: BlockMeta | None = None,
    ) -> None:
        while self._headings and self._headings[-1][0] >= level:
            self._headings.pop()
        self._headings.append((level, title))
        resolved = meta if meta is not None else BlockMeta(kind="heading")
        self._append_part(raw, meta=resolved)

    def body(
        self,
        text: str,
        *,
        meta: BlockMeta | None = None,
    ) -> None:
        if self._path is None and text.strip():
            self._path = self._current_path()
        resolved = meta if meta is not None else BlockMeta(kind="paragraph")
        self._append_part(text, meta=resolved)

    def _append_part(self, text: str, *, meta: BlockMeta) -> None:
        char_start = self._cursor + (1 if self._parts else 0)
        char_end = char_start + len(text)
        self._parts.append(text)
        self._cursor = char_end
        if len(self._blocks) < MAX_PAGE_BLOCKS and char_end <= MAX_PAGE_CHARS:
            self._blocks.append(
                PageBlock(meta.kind, char_start, char_end, bbox=meta.bbox, confidence=meta.confidence)
            )

    def has_content(self) -> bool:
        return bool(self._pages or self._parts)

    def end_page(
        self,
        *,
        readable: bool = True,
        scanned: bool = False,
        ocr_used: bool = False,
        ocr_confidence: int | None = None,
        page_kind: PageKind = "native",
    ) -> None:
        if len(self._pages) >= MAX_PAGES:
            raise Refusal("too_large")  # refused while building, before a hostile file fills memory
        path = self._path if self._path is not None else self._current_path()
        text = "\n".join(self._parts) if readable else None
        blocks = tuple(self._blocks) if readable else ()
        conf = ocr_confidence if (readable and ocr_used) else None
        self._pages.append(
            Page(
                len(self._pages) + 1,
                text,
                path,
                scanned,
                ocr_used,
                ocr_confidence=conf,
                page_kind=page_kind,
                blocks=blocks,
            )
        )
        self._parts = []
        self._cursor = 0
        self._blocks = []
        self._path = None

    def pages(self) -> tuple[Page, ...]:
        return tuple(self._pages)

    def _current_path(self) -> tuple[str, ...]:
        return tuple(title for _, title in self._headings)


class PreflightResult(TypedDict):
    pages_scanned: int
    pages_unreadable: int
    password_protected: bool
    ocr_confidence: int | None


class BlockResult(TypedDict):
    kind: BlockKind
    char_start: int
    char_end: int
    bbox: list[float] | None
    confidence: int | None


class OcrProvenanceResult(TypedDict):
    engine: str
    model_manifest_sha256: str | None
    languages: list[str]
    pages_ocr: int
    mean_confidence: int | None
    min_confidence: int | None


class PageResult(TypedDict):
    number: int
    text: str
    heading_path: list[str]
    ocr_used: bool
    ocr_confidence: int | None
    page_kind: PageKind
    blocks: list[BlockResult]


class ParseResult(TypedDict):
    sha256: str
    pages: list[PageResult]
    margins: str
    ocr_provenance: OcrProvenanceResult | None


def preflight_file(path: str, backends: Sequence[Backend]) -> PreflightResult:
    suffix, backend = _select_backend(path, backends)
    _, document = _read_with_backend(path, suffix, backend)
    return {
        "pages_scanned": sum(page.scanned for page in document.pages),
        "pages_unreadable": sum(page.text is None for page in document.pages),
        "password_protected": document.password_protected,
        "ocr_confidence": document.ocr_confidence,
    }


def parse_file(path: str, backends: Sequence[Backend]) -> ParseResult:
    suffix, backend = _select_backend(path, backends)
    try:
        data, document = _read_with_backend(path, suffix, backend)
        if document.password_protected:
            raise Refusal("password_protected")
        readable = [(page, page.text) for page in document.pages if page.text is not None]
        if document.pages and not readable:
            raise Refusal("unreadable")
        return {
            "sha256": hashlib.sha256(data).hexdigest(),
            "pages": [_page_result(page, text) for page, text in readable],
            "margins": document.margins,
            "ocr_provenance": _provenance_result(document.ocr_provenance),
        }
    finally:
        if isinstance(backend, Remembering):
            backend.forget()


def _select_backend(path: str, backends: Sequence[Backend]) -> tuple[str, Backend]:
    suffix = PurePath(path).suffix.lower()
    backend = next((b for b in backends if suffix in b.suffixes), None)
    if backend is None:
        raise Refusal("unsupported_format")
    return suffix, backend


def _read_with_backend(path: str, suffix: str, backend: Backend) -> tuple[bytes, Document]:
    data = read_bounded(path)
    document = backend.read(data, suffix, time.monotonic() + READ_SECONDS)
    if len(document.pages) > MAX_PAGES:
        if isinstance(backend, Remembering):
            backend.forget()
        raise Refusal("too_large")
    return data, document


def read_bounded(path: str) -> bytes:
    try:
        is_file = stat.S_ISREG(os.stat(path).st_mode)
        # A FIFO or a device would block or never end; only a regular file is read.
        data = _read_regular(path) if is_file else None
    except FileNotFoundError:
        raise Refusal("file_not_found") from None
    except OSError:
        raise Refusal("unreadable") from None
    if data is None:
        raise Refusal("unreadable")
    if len(data) > MAX_FILE_BYTES:
        raise Refusal("too_large")
    return data


def _read_regular(path: str) -> bytes:
    with open(path, "rb") as file:
        if os.fstat(file.fileno()).st_size > MAX_FILE_BYTES:
            raise Refusal("too_large")
        # One byte over the limit tells a file that grew after the size check from one that fits.
        return file.read(MAX_FILE_BYTES + 1)


def _provenance_result(provenance: OcrProvenance | None) -> OcrProvenanceResult | None:
    if provenance is None:
        return None
    return {
        "engine": provenance.engine,
        "model_manifest_sha256": provenance.model_manifest_sha256,
        "languages": list(provenance.languages),
        "pages_ocr": provenance.pages_ocr,
        "mean_confidence": provenance.mean_confidence,
        "min_confidence": provenance.min_confidence,
    }


def _block_result(block: PageBlock) -> BlockResult:
    return {
        "kind": block.kind,
        "char_start": block.char_start,
        "char_end": block.char_end,
        "bbox": list(block.bbox) if block.bbox is not None else None,
        "confidence": block.confidence,
    }


def _page_result(page: Page, text: str) -> PageResult:
    if len(text) > MAX_PAGE_CHARS:
        raise Refusal("too_large")
    return {
        "number": page.number,
        "text": text,
        # Keep the outermost headings; a longer label is cut, never invented.
        "heading_path": [title[:MAX_HEADING_CHARS] for title in page.heading_path[:MAX_HEADING_DEPTH]],
        "ocr_used": page.ocr_used,
        "ocr_confidence": page.ocr_confidence,
        "page_kind": page.page_kind,
        "blocks": [_block_result(block) for block in page.blocks[:MAX_PAGE_BLOCKS]],
    }
