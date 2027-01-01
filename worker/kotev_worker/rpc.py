"""JSON-RPC 2.0 over stdin and stdout, one JSON object per line.

The worker opens no network port. Logs go to stderr and carry the request id, the method and the
outcome code, never a path or document text. Every failure becomes an error reply with a fixed
code and message, and the loop ends only when stdin closes.
"""

from __future__ import annotations

import base64
import hashlib
import json
import logging
import math
import os
import socket
import sys
import time
import warnings
from collections.abc import Callable, Mapping, Sequence
from datetime import datetime
from enum import IntEnum
from typing import IO, Final, NoReturn

from kotev_worker import docling_backend, docx, parse, pii
from kotev_worker.builtin import BuiltinBackend

MAX_REQUEST_BYTES: Final = 4 << 20
MAX_REPLY_BYTES: Final = 64 << 20
MAX_PATH_CHARS: Final = 4096
MAX_REDACT_CHARS: Final = 512_000
MAX_REDACT_UTF8_BYTES: Final = 1 << 20
MAX_DOCX_PARAGRAPHS: Final = 5_000
BBOX_LEN: Final = 4
MAX_ID: Final = (1 << 53) - 1
_DISCARD_CHUNK: Final = 1 << 16
_BLOCKED_FAMILIES: Final = frozenset(
    family
    for family in (socket.AF_INET, socket.AF_INET6, getattr(socket, "AF_PACKET", None))
    if family is not None
)

log = logging.getLogger("kotev_worker")


class _OfflineSocket(socket.socket):
    def __init__(
        self,
        family: socket.AddressFamily | int = -1,
        type: socket.SocketKind | int = -1,
        proto: int = -1,
        fileno: int | None = None,
    ) -> None:
        if fileno is None and (family == -1 or family in _BLOCKED_FAMILIES):
            raise PermissionError("worker network disabled")
        super().__init__(family, type, proto, fileno)


def _refuse_network(*_args: object, **_kwargs: object) -> NoReturn:
    raise PermissionError("worker network disabled")


def block_network() -> None:
    """Denies IP socket creation and DNS resolution inside the worker process."""
    if socket.socket is _OfflineSocket:
        return
    socket.socket = _OfflineSocket  # type: ignore[misc]  # rebinding stdlib socket class
    socket.getaddrinfo = _refuse_network
    socket.create_connection = _refuse_network
    socket.gethostbyname = _refuse_network
    socket.gethostbyname_ex = _refuse_network
    socket.gethostbyaddr = _refuse_network
    socket.getnameinfo = _refuse_network


class _InvalidParams(Exception):
    pass


class Code(IntEnum):
    """Error codes. `worker/schema/reply.json` lists the same codes, titled with these names."""

    PARSE_ERROR = -32700
    INVALID_REQUEST = -32600
    METHOD_NOT_FOUND = -32601
    INVALID_PARAMS = -32602
    INTERNAL_ERROR = -32603
    UNSUPPORTED_FORMAT = -32001
    UNREADABLE = -32002
    PASSWORD_PROTECTED = -32003
    TOO_LARGE = -32004
    FILE_NOT_FOUND = -32005


Handler = Callable[[Mapping[str, object]], Mapping[str, object]]
Reply = dict[str, object]


def methods(backends: Sequence[parse.Backend]) -> dict[str, Handler]:
    return {
        "preflight": lambda params: parse.preflight_file(_require_path(params), backends),
        "parse": lambda params: parse.parse_file(_require_path(params), backends),
        "build_docx": _build_docx_handler,
        "redact_pii": _redact_pii_handler,
        "render_crop": _render_crop_handler,
    }


def _parse_bbox_param(raw: object) -> parse.NormalizedBbox:
    if not isinstance(raw, list) or len(raw) != BBOX_LEN:
        raise _InvalidParams
    coords: list[float] = []
    for item in raw:
        if isinstance(item, bool) or not isinstance(item, (int, float)):
            raise _InvalidParams
        try:
            value = float(item)
        except OverflowError:
            raise _InvalidParams from None
        if not math.isfinite(value):
            raise _InvalidParams
        coords.append(value)
    x0, y0, x1, y1 = coords
    if not (0.0 <= x0 < x1 <= 1.0 and 0.0 <= y0 < y1 <= 1.0):
        raise _InvalidParams
    return (x0, y0, x1, y1)


def _render_crop_handler(params: Mapping[str, object]) -> Mapping[str, object]:
    if not {"path", "page", "bbox"}.issubset(params) or not set(params).issubset(
        {"path", "page", "bbox", "max_width"}
    ):
        raise _InvalidParams
    path = params["path"]
    if (
        not isinstance(path, str)
        or not 0 < len(path) <= MAX_PATH_CHARS
        or "\0" in path
        or not os.path.isabs(path)
    ):
        raise _InvalidParams
    page = params["page"]
    if type(page) is not int or not 1 <= page <= parse.MAX_PAGES:
        raise _InvalidParams
    bbox = _parse_bbox_param(params["bbox"])
    max_width = params.get("max_width", parse.DEFAULT_CROP_WIDTH)
    if type(max_width) is not int or not parse.MIN_CROP_WIDTH <= max_width <= parse.MAX_CROP_WIDTH:
        raise _InvalidParams
    return docling_backend.render_crop(path, page, bbox, max_width=max_width)


def _require_path(params: Mapping[str, object]) -> str:
    path = _path_param(params)
    if path is None:
        raise _InvalidParams
    return path


def _parse_insertion(raw: object) -> docx.Insertion | None:
    if raw is None:
        return None
    if not isinstance(raw, dict) or raw.keys() != {"author", "at"}:
        raise _InvalidParams
    author, at_raw = raw["author"], raw["at"]
    if not isinstance(author, str) or not isinstance(at_raw, str) or not author.strip():
        raise _InvalidParams
    try:
        parsed_at = datetime.fromisoformat(at_raw)
        return docx.Insertion(author=author, at=parsed_at)
    except ValueError as err:
        raise _InvalidParams from err


def _parse_paragraph(raw: object) -> docx.Paragraph:
    if not isinstance(raw, dict) or raw.keys() != {"runs"} or not isinstance(raw["runs"], list):
        raise _InvalidParams
    runs: list[docx.Run] = []
    for item in raw["runs"]:
        if not isinstance(item, dict) or not set(item).issubset({"text", "inserted"}) or "text" not in item:
            raise _InvalidParams
        text = item["text"]
        if not isinstance(text, str):
            raise _InvalidParams
        runs.append(docx.Run(text=text, inserted=_parse_insertion(item.get("inserted"))))
    return docx.Paragraph(runs=tuple(runs))


def _build_docx_handler(params: Mapping[str, object]) -> Mapping[str, object]:
    if params.keys() != {"paragraphs"} or not isinstance(params["paragraphs"], list):
        raise _InvalidParams
    raw_paragraphs = params["paragraphs"]
    if len(raw_paragraphs) > MAX_DOCX_PARAGRAPHS:
        raise parse.Refusal("too_large")
    paragraphs = [_parse_paragraph(item) for item in raw_paragraphs]
    content = docx.write_docx(paragraphs)
    return {
        "docx_base64": base64.b64encode(content).decode("ascii"),
        "sha256": hashlib.sha256(content).hexdigest(),
    }


def _redact_pii_handler(params: Mapping[str, object]) -> Mapping[str, object]:
    if not set(params).issubset({"text", "language"}) or "text" not in params:
        raise _InvalidParams
    text = params["text"]
    language = params.get("language", "en")
    if not isinstance(text, str) or not isinstance(language, str) or language not in {"en", "fr"}:
        raise _InvalidParams
    if len(text) > MAX_REDACT_CHARS or len(text.encode("utf-8")) > MAX_REDACT_UTF8_BYTES:
        raise parse.Refusal("too_large")
    presidio = pii.presidio_detector(language)
    rules = pii.RuleBasedDetector()
    detector: pii.Detector = pii.CompositeDetector((presidio, rules)) if presidio is not None else rules
    engine = "presidio" if presidio is not None else "rule_based"
    result = pii.redact(text, detector)
    return {"text": result.text, "redactions": result.count, "engine": engine}


def handle(line: bytes, handlers: Mapping[str, Handler]) -> Reply | None:
    """Answers one request line. Returns None for a notification, which gets no reply."""
    try:
        request = json.loads(line.decode("utf-8"))
    except (ValueError, RecursionError):
        return _error(None, Code.PARSE_ERROR)
    if not isinstance(request, dict) or request.get("jsonrpc") != "2.0":
        return _error(None, Code.INVALID_REQUEST)
    if "id" not in request:
        return None  # a notification: no reply, and nothing runs
    request_id = request["id"]
    if type(request_id) is not int or not 0 <= request_id <= MAX_ID:
        return _error(None, Code.INVALID_REQUEST)
    return _dispatch(request_id, request, handlers)


def _dispatch(request_id: int, request: dict[str, object], handlers: Mapping[str, Handler]) -> Reply:
    method = request.get("method")
    handler = handlers.get(method) if isinstance(method, str) else None
    if handler is None:
        return _error(request_id, Code.METHOD_NOT_FOUND)
    params = request.get("params")
    if not isinstance(params, dict):
        return _error(request_id, Code.INVALID_PARAMS)
    return _call(request_id, str(method), handler, params)


def _path_param(params: object) -> str | None:
    if not isinstance(params, dict) or params.keys() != {"path"}:
        return None
    path = params["path"]
    if not isinstance(path, str) or not 0 < len(path) <= MAX_PATH_CHARS or "\0" in path:
        return None
    # The worker's working directory is not the app's, so a relative path would name another file.
    return path if os.path.isabs(path) else None


def _call(request_id: int, method: str, handler: Handler, params: Mapping[str, object]) -> Reply:
    started = time.monotonic()
    try:
        result = dict(handler(params))
    except _InvalidParams:
        code = Code.INVALID_PARAMS
    except parse.Refusal as refusal:
        code = Code[refusal.reason.upper()]
    except Exception as error:  # noqa: BLE001 - a parser bug must cost one reply, not the worker
        # The exception's type only: its message and traceback may hold the path or document text.
        log.error("id=%d method=%s internal error %s", request_id, method, type(error).__name__)  # noqa: TRY400
        code = Code.INTERNAL_ERROR
    else:
        log.info("id=%d method=%s ok in %d ms", request_id, method, (time.monotonic() - started) * 1000)
        return {"jsonrpc": "2.0", "id": request_id, "result": result}
    log.info("id=%d method=%s refused %s", request_id, method, code.name.lower())
    return _error(request_id, code)


def _error(request_id: int | None, code: Code) -> Reply:
    return {"jsonrpc": "2.0", "id": request_id, "error": {"code": int(code), "message": code.name.lower()}}


def encode(reply: Reply) -> bytes:
    """One reply line. A reply that cannot be encoded, or would be too long, becomes an error."""
    request_id = reply.get("id")
    try:
        line = json.dumps(reply, ensure_ascii=False, allow_nan=False, separators=(",", ":")).encode("utf-8")
    except (ValueError, TypeError):
        line = json.dumps(_error(_as_id(request_id), Code.INTERNAL_ERROR)).encode("utf-8")
    if len(line) + 1 > MAX_REPLY_BYTES:
        line = json.dumps(_error(_as_id(request_id), Code.TOO_LARGE)).encode("utf-8")
    return line + b"\n"


def _as_id(value: object) -> int | None:
    return value if type(value) is int else None


def serve(stdin: IO[bytes], stdout: IO[bytes], handlers: Mapping[str, Handler]) -> None:
    while line := stdin.readline(MAX_REQUEST_BYTES + 1):
        if len(line) > MAX_REQUEST_BYTES and not line.endswith(b"\n"):
            _discard_rest_of_line(stdin)
            log.warning("request line over %d bytes refused", MAX_REQUEST_BYTES)
            reply: Reply | None = _error(None, Code.INVALID_REQUEST)
        else:
            reply = handle(line, handlers)
        if reply is None:
            continue
        try:
            stdout.write(encode(reply))
            stdout.flush()
        except BrokenPipeError:
            return


def _discard_rest_of_line(stdin: IO[bytes]) -> None:
    while chunk := stdin.readline(_DISCARD_CHUNK):
        if chunk.endswith(b"\n"):
            return


def main() -> None:
    block_network()
    # Library warnings can quote names from inside a hostile file, so none reach stderr.
    warnings.simplefilter("ignore")
    logging.basicConfig(
        stream=sys.stderr, level=logging.INFO, format="kotev_worker %(levelname)s %(message)s"
    )
    # Replies get their own copy of fd 1, and fd 1 becomes stderr: a stray print() or a native
    # library writing to stdout would otherwise corrupt the reply stream.
    sys.stdout.flush()
    replies = os.fdopen(os.dup(sys.stdout.fileno()), "wb")
    os.dup2(sys.stderr.fileno(), sys.stdout.fileno())
    extra = docling_backend.available()
    installed: tuple[parse.Backend, ...] = (BuiltinBackend(extra_backends=extra), *extra)
    backends = [parse.Remembering(backend) for backend in installed]
    serve(sys.stdin.buffer, replies, methods(backends))
