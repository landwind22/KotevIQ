from __future__ import annotations

import hashlib
import importlib.util
import json
import logging
import subprocess
import sys
import types
from collections.abc import Mapping, Sequence
from pathlib import Path
from typing import Any

import pytest
from support import WORKER_DIR

from kotev_worker import docling_backend, parse, verify_models


def _write_manifest(folder: Path, entries: Sequence[Mapping[str, object]]) -> Path:
    manifest = folder / "models.json"
    manifest.write_text(json.dumps(entries), encoding="utf-8")
    return manifest


def _sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def test_owasp_llm03_worker_valid_manifest_verifies_and_returns_digest(tmp_path: Path) -> None:
    models = tmp_path / "models"
    target = models / "sub" / "model.onnx"
    target.parent.mkdir(parents=True)
    payload = b"verified-model-bytes"
    target.write_bytes(payload)
    manifest = _write_manifest(
        tmp_path,
        [{"path": "sub/model.onnx", "bytes": len(payload), "sha256": _sha256(payload)}],
    )
    verified = verify_models.verify_folder(models, manifest)
    assert verified.file_count == 1
    assert len(verified.manifest_sha256) == 64


def test_owasp_llm03_worker_tampered_model_refused(tmp_path: Path) -> None:
    models = tmp_path / "models"
    target = models / "model.onnx"
    target.parent.mkdir(parents=True)
    payload = b"good-bytes"
    target.write_bytes(b"evil-bytes")
    manifest = _write_manifest(
        tmp_path,
        [{"path": "model.onnx", "bytes": len(payload), "sha256": _sha256(payload)}],
    )
    with pytest.raises(verify_models.ModelVerificationError) as err:
        verify_models.verify_folder(models, manifest)
    assert err.value.reason == "hash_mismatch"


def test_owasp_llm03_worker_wrong_size_refused_before_hashing(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    models = tmp_path / "models"
    target = models / "model.onnx"
    target.parent.mkdir(parents=True)
    payload = b"short"
    target.write_bytes(payload)
    manifest = _write_manifest(
        tmp_path,
        [{"path": "model.onnx", "bytes": len(payload) + 10, "sha256": _sha256(payload)}],
    )

    def fail_digest(*_args: object, **_kwargs: object) -> Any:
        raise AssertionError("file_digest must not run when byte size mismatches")

    monkeypatch.setattr(hashlib, "file_digest", fail_digest)
    with pytest.raises(verify_models.ModelVerificationError) as err:
        verify_models.verify_folder(models, manifest)
    assert err.value.reason == "size_mismatch"


def test_owasp_llm03_worker_missing_file_and_symlink_escape_refused(tmp_path: Path) -> None:
    models = tmp_path / "models"
    models.mkdir()
    outside = tmp_path / "outside.onnx"
    outside.write_bytes(b"outside")
    manifest = _write_manifest(
        tmp_path,
        [{"path": "nested/model.onnx", "sha256": _sha256(b"outside")}],
    )
    with pytest.raises(verify_models.ModelVerificationError) as missing_err:
        verify_models.verify_folder(models, manifest)
    assert missing_err.value.reason == "file_missing"

    outside_dir = tmp_path / "outside_dir"
    outside_dir.mkdir()
    (outside_dir / "model.onnx").write_bytes(b"outside")
    try:
        (models / "nested").symlink_to(outside_dir)
    except OSError:
        if sys.platform != "win32":
            raise
    else:
        with pytest.raises(verify_models.ModelVerificationError) as dir_link_err:
            verify_models.verify_folder(models, manifest)
        assert dir_link_err.value.reason == "symlink_escape"

        (models / "nested").unlink()
        (models / "nested").mkdir()
        (models / "nested" / "model.onnx").symlink_to(outside)
        with pytest.raises(verify_models.ModelVerificationError) as file_link_err:
            verify_models.verify_folder(models, manifest)
        assert file_link_err.value.reason == "symlink_escape"

    bad_manifest = _write_manifest(
        tmp_path,
        [{"path": "../outside.onnx", "sha256": _sha256(b"outside")}],
    )
    with pytest.raises(verify_models.ModelVerificationError) as bad_err:
        verify_models.verify_folder(models, bad_manifest)
    assert bad_err.value.reason == "manifest_invalid"


def test_verify_manifest_rejects_duplicates_and_non_canonical_paths(tmp_path: Path) -> None:
    models = tmp_path / "models"
    models.mkdir()
    digest = _sha256(b"ok")
    for entries in (
        [{"path": "a.onnx", "sha256": digest}, {"path": "a.onnx", "sha256": digest}],
        [{"path": "a.onnx", "sha256": digest}, {"path": "A.onnx", "sha256": digest}],
        [{"path": "sub//a.onnx", "sha256": digest}],
        [{"path": "sub/./a.onnx", "sha256": digest}],
        [{"path": ".", "sha256": digest}],
    ):
        manifest = _write_manifest(tmp_path, entries)
        with pytest.raises(verify_models.ModelVerificationError) as err:
            verify_models.verify_folder(models, manifest)
        assert err.value.reason == "manifest_invalid"


def test_owasp_llm03_docling_available_fails_closed_on_tampered_model(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, caplog: pytest.LogCaptureFixture
) -> None:
    models = tmp_path / "models"
    models.mkdir()
    monkeypatch.setattr(docling_backend, "MODELS", models)
    monkeypatch.setattr(importlib.util, "find_spec", lambda name: object())

    def refuse_verify(_folder: Path) -> verify_models.VerifiedManifest:
        raise verify_models.ModelVerificationError("hash_mismatch")

    monkeypatch.setattr(verify_models, "verify_folder", refuse_verify)
    with caplog.at_level(logging.ERROR, logger="kotev_worker"):
        backends = docling_backend.available()
    assert len(backends) == 1
    assert ".pdf" not in backends[0].suffixes
    assert ".png" not in backends[0].suffixes
    assert any("hash_mismatch" in record.getMessage() for record in caplog.records)
    assert all(str(models) not in record.getMessage() for record in caplog.records)


def test_decompression_bomb_image_returns_unreadable(monkeypatch: pytest.MonkeyPatch) -> None:
    class FakeBombError(Exception):
        pass

    class FakeUnidentifiedError(Exception):
        pass

    class FakeImageModule:
        DecompressionBombError = FakeBombError
        UnidentifiedImageError = FakeUnidentifiedError
        MAX_IMAGE_PIXELS = 0

        @staticmethod
        def open(_stream: object) -> Any:
            raise FakeBombError("too many pixels")

    class _FakePilModule(types.ModuleType):
        Image: type[FakeImageModule]

    fake_pil = _FakePilModule("PIL")
    fake_pil.Image = FakeImageModule
    monkeypatch.setitem(sys.modules, "PIL", fake_pil)
    backend = docling_backend.DoclingBackend(Path("/unused"))
    result = backend.read(b"not-a-real-image", ".png", float("inf"))
    assert result == parse.Document.unreadable()
    assert FakeImageModule.MAX_IMAGE_PIXELS == docling_backend.MAX_IMAGE_PIXELS


def test_multiframe_image_exceeding_pixel_budget_on_later_frame_returns_unreadable(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    class FakeBombError(Exception):
        pass

    class FakeUnidentifiedError(Exception):
        pass

    class FakeMultiFrameImage:
        n_frames = 2

        def __init__(self) -> None:
            self.size = (1000, 1000)

        def seek(self, index: int) -> None:
            self.size = (10_000, 5_000) if index == 1 else (1000, 1000)

        def __enter__(self) -> FakeMultiFrameImage:
            return self

        def __exit__(self, *_args: object) -> None:
            return None

    class FakeImageModule:
        DecompressionBombError = FakeBombError
        UnidentifiedImageError = FakeUnidentifiedError
        MAX_IMAGE_PIXELS = 0

        @staticmethod
        def open(_stream: object) -> FakeMultiFrameImage:
            return FakeMultiFrameImage()

    class _FakePilModule(types.ModuleType):
        Image: type[FakeImageModule]

    fake_pil = _FakePilModule("PIL")
    fake_pil.Image = FakeImageModule
    monkeypatch.setitem(sys.modules, "PIL", fake_pil)
    backend = docling_backend.DoclingBackend(Path("/unused"))
    assert backend.read(b"fake-tiff", ".tiff", float("inf")) == parse.Document.unreadable()


def test_remembering_reuses_preflight_then_releases_after_parse(tmp_path: Path) -> None:
    calls = 0

    class CountingBackend:
        suffixes = frozenset({".txt"})

        def read(self, data: bytes, _suffix: str, _until: float) -> parse.Document:
            nonlocal calls
            calls += 1
            return parse.Document((parse.Page(1, data.decode("utf-8")),))

    path = tmp_path / "note.txt"
    path.write_text("hello tender", encoding="utf-8")
    remembered = parse.Remembering(CountingBackend())
    assert parse.preflight_file(str(path), [remembered])["pages_unreadable"] == 0
    assert calls == 1
    assert parse.parse_file(str(path), [remembered])["pages"][0]["text"] == "hello tender"
    assert calls == 1
    assert parse.parse_file(str(path), [remembered])["pages"][0]["text"] == "hello tender"
    assert calls == 2


def test_remembering_releases_oversized_document_on_too_large_refusal(tmp_path: Path) -> None:
    class OversizedBackend:
        suffixes = frozenset({".txt"})

        def read(self, _data: bytes, _suffix: str, _until: float) -> parse.Document:
            return parse.Document(tuple(parse.Page(i + 1, "x") for i in range(parse.MAX_PAGES + 1)))

    path = tmp_path / "huge.txt"
    path.write_text("x", encoding="utf-8")
    remembered = parse.Remembering(OversizedBackend())
    with pytest.raises(parse.Refusal) as preflight_err:
        parse.preflight_file(str(path), [remembered])
    assert preflight_err.value.reason == "too_large"
    assert remembered._last is None

    with pytest.raises(parse.Refusal) as parse_err:
        parse.parse_file(str(path), [remembered])
    assert parse_err.value.reason == "too_large"
    assert remembered._last is None


def test_worker_subprocess_blocks_ip_sockets_and_dns() -> None:
    script = (
        "import os, socket\n"
        "from kotev_worker import rpc\n"
        "rpc.block_network()\n"
        "rpc.block_network()\n"
        "actions = [\n"
        "    lambda: socket.socket(),\n"
        "    lambda: socket.socket(-1, socket.SOCK_STREAM),\n"
        "    lambda: socket.socket(socket.AF_INET, socket.SOCK_STREAM),\n"
        "    lambda: socket.socket(socket.AF_INET6, socket.SOCK_STREAM),\n"
        "    lambda: socket.getaddrinfo('example.com', 443),\n"
        "    lambda: socket.create_connection(('127.0.0.1', 80)),\n"
        "    lambda: socket.gethostbyname('example.com'),\n"
        "    lambda: socket.gethostbyname_ex('example.com'),\n"
        "    lambda: socket.gethostbyaddr('127.0.0.1'),\n"
        "    lambda: socket.getnameinfo(('127.0.0.1', 80), 0),\n"
        "]\n"
        "if hasattr(socket, 'AF_PACKET'):\n"
        "    actions.append(lambda: socket.socket(socket.AF_PACKET, socket.SOCK_RAW))\n"
        "for action in actions:\n"
        "    try:\n"
        "        action()\n"
        "    except PermissionError:\n"
        "        continue\n"
        "    raise SystemExit('network call was not refused')\n"
        "if hasattr(socket, 'AF_UNIX'):\n"
        "    left, right = socket.socketpair()\n"
        "    try:\n"
        "        dup_fd = os.dup(left.fileno())\n"
        "        wrapped = socket.socket(fileno=dup_fd)\n"
        "        try:\n"
        "            assert wrapped.family == socket.AF_UNIX\n"
        "        finally:\n"
        "            wrapped.close()\n"
        "    finally:\n"
        "        left.close()\n"
        "        right.close()\n"
    )
    proc = subprocess.run(
        [sys.executable, "-c", script],
        cwd=WORKER_DIR,
        capture_output=True,
        text=True,
        check=False,
    )
    assert proc.returncode == 0, proc.stderr
