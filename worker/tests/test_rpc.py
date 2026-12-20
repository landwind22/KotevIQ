"""The RPC loop, driven through real pipes the way the Rust client drives it."""

from __future__ import annotations

import base64
import io
import json
import subprocess
import sys
import zipfile
from collections.abc import Iterator, Mapping
from pathlib import Path
from typing import Any

import pytest
from support import WORKER_DIR, assert_conforms, deflate_spaces, one_entry_zip, zip_bytes

from kotev_worker import rpc
from kotev_worker.parse import Refusal


class Worker:
    def __init__(self) -> None:
        self.process = subprocess.Popen(
            [sys.executable, str(WORKER_DIR / "main.py")],
            cwd=WORKER_DIR,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        self._next_id = 0

    def send(self, line: bytes) -> None:
        assert self.process.stdin is not None
        self.process.stdin.write(line)
        self.process.stdin.flush()

    def reply(self) -> dict[str, Any]:
        assert self.process.stdout is not None
        line = self.process.stdout.readline()
        assert line.endswith(b"\n"), "the worker died or sent a partial line"
        reply: dict[str, Any] = json.loads(line)
        assert_conforms(reply, "reply.json")
        return reply

    def call(self, method: str, params: object) -> dict[str, Any]:
        self._next_id += 1
        request = {"jsonrpc": "2.0", "id": self._next_id, "method": method, "params": params}
        self.send(json.dumps(request).encode() + b"\n")
        reply = self.reply()
        assert reply["id"] == self._next_id
        return reply

    def assert_alive(self, tmp_path: Path) -> None:
        probe = tmp_path / "probe.txt"
        probe.write_text("still here", encoding="utf-8")
        assert self.call("parse", {"path": str(probe)})["result"]["pages"][0]["text"] == "still here"

    def close(self) -> tuple[int, bytes]:
        assert self.process.stdin is not None
        assert self.process.stderr is not None
        self.process.stdin.close()
        stderr = self.process.stderr.read()
        return self.process.wait(timeout=10), stderr


@pytest.fixture
def worker() -> Iterator[Worker]:
    started = Worker()
    yield started
    if started.process.stdin is not None and not started.process.stdin.closed:
        started.process.stdin.close()
    try:
        started.process.wait(timeout=10)
    finally:
        started.process.kill()


def error_code(reply: Mapping[str, Any]) -> int:
    code: int = reply["error"]["code"]
    return code


def test_fr_80_preflight_and_parse_answer_over_stdio(worker: Worker, tmp_path: Path) -> None:
    pack = tmp_path / "pack.txt"
    pack.write_bytes(b"page one\fpage two")
    preflight = worker.call("preflight", {"path": str(pack)})["result"]
    parsed = worker.call("parse", {"path": str(pack)})["result"]
    assert_conforms(preflight, "preflight.result.json")
    assert_conforms(parsed, "parse.result.json")
    assert preflight == {
        "pages_scanned": 0,
        "pages_unreadable": 0,
        "password_protected": False,
        "ocr_confidence": None,
    }
    assert [page["text"] for page in parsed["pages"]] == ["page one", "page two"]


def test_an_unknown_method_is_refused_and_the_loop_lives(worker: Worker, tmp_path: Path) -> None:
    assert error_code(worker.call("format_disk", {"path": "/"})) == rpc.Code.METHOD_NOT_FOUND
    worker.assert_alive(tmp_path)


@pytest.mark.parametrize(
    "line",
    [
        b"{not json\n",
        b"\xff\xfe\x00{}\n",
        b"[" * 200_000 + b"\n",
        b"\n",
        b'{"jsonrpc": "2.0", "id": 1e999999}\n',
    ],
    ids=["malformed", "invalid-utf8", "deep-nesting", "blank", "number-overflow"],
)
def test_an_unreadable_line_is_a_parse_error_and_the_loop_lives(
    worker: Worker, tmp_path: Path, line: bytes
) -> None:
    worker.send(line)
    reply = worker.reply()
    assert reply["id"] is None
    assert error_code(reply) in {rpc.Code.PARSE_ERROR, rpc.Code.INVALID_REQUEST}
    worker.assert_alive(tmp_path)


def test_a_50_mb_line_is_refused_and_the_loop_lives(worker: Worker, tmp_path: Path) -> None:
    worker.send(
        b'{"jsonrpc": "2.0", "id": 1, "method": "parse", "params": {"path": "' + b"a" * (50 << 20) + b'"}}\n'
    )
    reply = worker.reply()
    assert (reply["id"], error_code(reply)) == (None, rpc.Code.INVALID_REQUEST)
    worker.assert_alive(tmp_path)


@pytest.mark.parametrize(
    "line",
    [b"[]", b"[1, 2]", b'"text"', b'{"id": 1, "method": "parse"}', b'{"jsonrpc": "1.0", "id": 1}'],
    ids=["batch", "array", "string", "no-version", "old-version"],
)
def test_a_line_that_is_not_a_request_is_an_invalid_request(
    worker: Worker, tmp_path: Path, line: bytes
) -> None:
    worker.send(line + b"\n")
    assert error_code(worker.reply()) == rpc.Code.INVALID_REQUEST
    worker.assert_alive(tmp_path)


def test_a_notification_gets_no_reply(worker: Worker, tmp_path: Path) -> None:
    worker.send(b'{"jsonrpc": "2.0", "method": "parse", "params": {"path": "/x.txt"}}\n')
    worker.assert_alive(tmp_path)  # the next reply read is the probe's, so the notification got none


@pytest.mark.parametrize(
    "params",
    [
        None,
        {},
        {"path": "relative.txt"},
        {"path": "/a\0b.txt"},
        {"path": 7},
        {"path": "/a.txt", "x": 1},
        {"path": "/" + "a" * rpc.MAX_PATH_CHARS},
        ["/a.txt"],
    ],
    ids=["none", "empty", "relative", "nul", "not-string", "extra-key", "too-long", "positional"],
)
def test_bad_params_are_invalid_params(worker: Worker, tmp_path: Path, params: object) -> None:
    assert error_code(worker.call("parse", params)) == rpc.Code.INVALID_PARAMS
    worker.assert_alive(tmp_path)


def test_a_missing_file_is_file_not_found(worker: Worker, tmp_path: Path) -> None:
    assert error_code(worker.call("parse", {"path": str(tmp_path / "gone.txt")})) == rpc.Code.FILE_NOT_FOUND


@pytest.mark.parametrize("declared_mib", [96, 0], ids=["honest-size", "lying-size"])
def test_a_zip_bomb_docx_is_answered_and_the_loop_lives(
    worker: Worker, tmp_path: Path, declared_mib: int
) -> None:
    bomb = tmp_path / "bomb.docx"
    bomb.write_bytes(one_entry_zip("word/document.xml", deflate_spaces(96), (declared_mib << 20) or 1000))
    assert worker.call("preflight", {"path": str(bomb)})["result"]["pages_unreadable"] == 1
    assert error_code(worker.call("parse", {"path": str(bomb)})) == rpc.Code.UNREADABLE
    worker.assert_alive(tmp_path)


def test_an_xml_entity_bomb_is_answered_and_the_loop_lives(worker: Worker, tmp_path: Path) -> None:
    entities = "".join(f'<!ENTITY e{n} "&e{n - 1};&e{n - 1};&e{n - 1};&e{n - 1};">' for n in range(1, 30))
    xml = f'<?xml version="1.0"?><!DOCTYPE d [<!ENTITY e0 "boom">{entities}]><d>&e29;</d>'
    bomb = tmp_path / "laughs.docx"
    bomb.write_bytes(zip_bytes({"word/document.xml": xml.encode()}))
    assert error_code(worker.call("parse", {"path": str(bomb)})) == rpc.Code.UNREADABLE
    worker.assert_alive(tmp_path)


def test_stderr_carries_no_path_and_no_document_text(worker: Worker, tmp_path: Path) -> None:
    secret = tmp_path / "Bid for Client X.txt"
    secret.write_text("price 4.2 million, confidential", encoding="utf-8")
    worker.call("parse", {"path": str(secret)})
    worker.call("preflight", {"path": str(tmp_path / "missing Client X.txt")})
    worker.call("parse", {"path": str(tmp_path / "Client X.pdf")})
    exit_code, stderr = worker.close()
    assert exit_code == 0
    assert b"id=1 method=parse ok" in stderr
    for leak in (b"Client X", b"confidential", b"4.2 million", str(tmp_path).encode()):
        assert leak not in stderr


NOISY_WORKER = """
import os
from kotev_worker import parse, rpc

original = parse.preflight_file

def noisy(path, backends):
    print("python print")
    os.write(1, b"native write\\n")
    return original(path, backends)

parse.preflight_file = noisy
rpc.main()
"""


def test_stray_writes_to_stdout_never_reach_the_reply_stream(tmp_path: Path) -> None:
    pack = tmp_path / "pack.txt"
    pack.write_text("text", encoding="utf-8")
    request = {"jsonrpc": "2.0", "id": 1, "method": "preflight", "params": {"path": str(pack)}}
    done = subprocess.run(
        [sys.executable, "-c", NOISY_WORKER],
        cwd=WORKER_DIR,
        input=json.dumps(request).encode() + b"\n",
        capture_output=True,
        timeout=30,
        check=True,
    )
    assert [json.loads(line)["id"] for line in done.stdout.splitlines()] == [1]
    assert b"python print" in done.stderr
    assert b"native write" in done.stderr


def test_the_worker_exits_cleanly_when_stdin_closes(worker: Worker) -> None:
    assert worker.close()[0] == 0


def test_handle_refuses_ids_outside_the_schema() -> None:
    handlers = rpc.methods(())
    for request_id in (True, -1, "7", 1.5, None, rpc.MAX_ID + 1):
        line = json.dumps({"jsonrpc": "2.0", "id": request_id, "method": "parse", "params": {"path": "/a"}})
        assert rpc.handle(line.encode(), handlers) == rpc._error(None, rpc.Code.INVALID_REQUEST)


def test_a_crashing_backend_costs_one_reply_and_says_nothing_of_the_crash() -> None:
    def crash(params: Mapping[str, object]) -> Mapping[str, object]:
        raise RuntimeError(f"cannot open {params.get('path')}: secret text")

    line = b'{"jsonrpc": "2.0", "id": 3, "method": "parse", "params": {"path": "/Client X.txt"}}'
    reply = rpc.handle(line, {"parse": crash})
    assert reply == {"jsonrpc": "2.0", "id": 3, "error": {"code": -32603, "message": "internal_error"}}


def test_each_refusal_maps_to_its_own_code() -> None:
    def refuse(_params: Mapping[str, object]) -> Mapping[str, object]:
        raise Refusal("password_protected")

    line = b'{"jsonrpc": "2.0", "id": 4, "method": "parse", "params": {"path": "/a.docx"}}'
    assert rpc.handle(line, {"parse": refuse}) == rpc._error(4, rpc.Code.PASSWORD_PROTECTED)


def test_fr_01_zip_pack_parses_nested_documents_and_rejects_traversal(worker: Worker, tmp_path: Path) -> None:
    pack = tmp_path / "tender-pack.zip"
    pack.write_bytes(
        zip_bytes(
            {
                "01_itt.md": b"# Scope\nThe contractor shall hold ISO 9001.",
                "02_annex.txt": b"Annex A\fAnnex B",
                "../escape.txt": b"must be ignored",
                "__MACOSX/._junk.txt": b"ignored",
            }
        )
    )
    parsed = worker.call("parse", {"path": str(pack)})["result"]
    assert_conforms(parsed, "parse.result.json")
    assert [(p["number"], p["heading_path"][0]) for p in parsed["pages"]] == [
        (1, "01_itt.md"),
        (2, "02_annex.txt"),
        (3, "02_annex.txt"),
    ]
    assert all("must be ignored" not in p["text"] for p in parsed["pages"])


def test_fr_36_build_docx_rpc_emits_valid_tracked_changes_word_file(worker: Worker) -> None:
    reply = worker.call(
        "build_docx",
        {
            "paragraphs": [
                {
                    "runs": [
                        {"text": "Original text. "},
                        {
                            "text": "Added compliance clause.",
                            "inserted": {"author": "Authority", "at": "2027-02-26T10:00:00Z"},
                        },
                    ]
                }
            ]
        },
    )["result"]
    assert_conforms(reply, "build_docx.result.json")
    raw = base64.b64decode(reply["docx_base64"])
    with zipfile.ZipFile(io.BytesIO(raw)) as zf:
        xml = zf.read("word/document.xml").decode("utf-8")
    assert "<w:ins " in xml
    assert "Added compliance clause." in xml


def test_c_13_redact_pii_rpc_redacts_identifiers_over_stdio(worker: Worker) -> None:
    reply = worker.call(
        "redact_pii",
        {"text": "Contact bid@epc.example or +234 800 555 0199 ref 123456789."},
    )["result"]
    assert_conforms(reply, "redact_pii.result.json")
    assert reply["redactions"] == 3
    assert "bid@epc.example" not in reply["text"]
    assert "[EMAIL]" in reply["text"]


def test_a_reply_too_long_for_the_client_becomes_too_large(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(rpc, "MAX_REPLY_BYTES", 100)
    line = rpc.encode({"jsonrpc": "2.0", "id": 5, "result": {"text": "x" * 200}})
    assert json.loads(line) == rpc._error(5, rpc.Code.TOO_LARGE)


def test_a_reply_that_cannot_be_encoded_becomes_an_internal_error() -> None:
    line = rpc.encode({"jsonrpc": "2.0", "id": 6, "result": {"score": float("nan")}})
    assert json.loads(line) == rpc._error(6, rpc.Code.INTERNAL_ERROR)
