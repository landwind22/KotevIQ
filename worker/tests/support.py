from __future__ import annotations

import io
import json
import zipfile
import zlib
from pathlib import Path
from typing import Any

from jsonschema import Draft202012Validator

from kotev_worker import parse
from kotev_worker.builtin import BuiltinBackend

WORKER_DIR = Path(__file__).resolve().parent.parent
SCHEMA_DIR = WORKER_DIR / "schema"
BACKENDS: tuple[parse.Backend, ...] = (BuiltinBackend(),)


def load_schema(name: str) -> dict[str, Any]:
    schema: dict[str, Any] = json.loads((SCHEMA_DIR / name).read_text(encoding="utf-8"))
    return schema


def assert_conforms(instance: object, schema_name: str) -> None:
    errors = [error.message for error in Draft202012Validator(load_schema(schema_name)).iter_errors(instance)]
    assert errors == [], f"{schema_name}: {errors}"


def preflight(path: Path) -> parse.PreflightResult:
    result = parse.preflight_file(str(path), BACKENDS)
    assert_conforms(result, "preflight.result.json")
    return result


def parse_pages(path: Path) -> parse.ParseResult:
    result = parse.parse_file(str(path), BACKENDS)
    assert_conforms(result, "parse.result.json")
    return result


def zip_bytes(members: dict[str, bytes]) -> bytes:
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
        for name, content in members.items():
            archive.writestr(name, content)
    return buffer.getvalue()


def deflate_spaces(mib: int) -> bytes:
    """A raw deflate stream of `mib` MiB of spaces. It compresses about a thousand to one."""
    compressor = zlib.compressobj(9, zlib.DEFLATED, -15)
    chunk = b" " * (1 << 20)
    return b"".join(compressor.compress(chunk) for _ in range(mib)) + compressor.flush()


def one_entry_zip(name: str, deflated: bytes, declared_size: int, crc: int = 0) -> bytes:
    """A one-entry zip archive built by hand, so it can declare any size the test wants."""
    encoded = name.encode()

    def u16(value: int) -> bytes:
        return value.to_bytes(2, "little")

    def u32(value: int) -> bytes:
        return (value & 0xFFFFFFFF).to_bytes(4, "little")

    common = u16(0) + u16(8) + u32(0) + u32(crc) + u32(len(deflated)) + u32(declared_size) + u16(len(encoded))
    local = b"PK\x03\x04" + u16(20) + common + u16(0) + encoded
    central = b"PK\x01\x02" + u16(20) + u16(20) + common + u16(0) * 4 + u32(0) + u32(0) + encoded
    body = local + deflated
    end = b"PK\x05\x06" + u32(0) + u16(1) + u16(1) + u32(len(central)) + u32(len(body)) + u16(0)
    return body + central + end


W_NS = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
R_NS = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
RELATIONSHIPS_NS = "http://schemas.openxmlformats.org/package/2006/relationships"


def margin_reference(name: str, page: str = "default") -> str:
    """How a section refers to the header or footer part `name`."""
    return f'<w:{name.rstrip("0123456789")}Reference w:type="{page}" r:id="{name}"/>'


def word_document(body: str, margins: dict[str, str] | None = None, sections: str | None = None) -> bytes:
    """A .docx whose document.xml body is the given markup, with the `w` prefix bound.

    `margins` holds the markup of other parts by name, such as `header1` or `footer2`. Each header and footer
    is on every page of a section, unless `sections` says otherwise.
    """
    names = [name for name in margins or {} if name.startswith(("header", "footer"))]
    if sections is None:
        sections = "".join(f"<w:sectPr>{margin_reference(name)}</w:sectPr>" for name in names)
    parts = {"document": f"<w:body>{body}{sections}</w:body>", **(margins or {})}
    root = f'<?xml version="1.0"?><w:part xmlns:w="{W_NS}" xmlns:r="{R_NS}">'
    members = {f"word/{name}.xml": f"{root}{markup}</w:part>".encode() for name, markup in parts.items()}
    targets = "".join(f'<Relationship Id="{name}" Target="{name}.xml"/>' for name in names)
    relationships = f'<Relationships xmlns="{RELATIONSHIPS_NS}">{targets}</Relationships>'.encode()
    return zip_bytes(
        {"[Content_Types].xml": b"<Types/>", "word/_rels/document.xml.rels": relationships, **members}
    )
