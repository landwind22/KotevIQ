"""Untrusted tender bytes and Word-writer text must not crash the worker."""

from __future__ import annotations

import io
import zipfile
from pathlib import Path
from xml.etree import ElementTree

from kotev_worker import docx, parse
from kotev_worker.builtin import BuiltinBackend
from kotev_worker.docx import Paragraph, Run
from kotev_worker.parse import Refusal

BACKENDS = (BuiltinBackend(),)


def test_fuzz_parser_bytes_never_crash(tmp_path: Path) -> None:
    suffixes = (".txt", ".docx", ".pdf", ".bin")
    for n in range(64):
        path = tmp_path / f"sample-{n}{suffixes[n % len(suffixes)]}"
        path.write_bytes(bytes([n]) * (n * 11))
        try:
            result = parse.parse_file(str(path), BACKENDS)
        except Refusal:
            continue
        assert "pages" in result


def test_fuzz_word_writer_text_never_crashes() -> None:
    hostile = [
        "clause <w:t>injected</w:t>",
        "nul\x00bell\x07",
        "ampersand & quote \" apostrophe '",
        "lone\ud800surrogate",
        "x" * 4096,
    ]
    paragraphs = [Paragraph(runs=(Run(text=text),)) for text in hostile]
    raw = docx.write_docx(paragraphs)
    with zipfile.ZipFile(io.BytesIO(raw)) as archive:
        xml = archive.read("word/document.xml")
    ElementTree.fromstring(xml)
    assert b"injected" in xml
    assert b"\x00" not in xml
