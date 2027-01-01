"""Runtime integrity check for bundled PDF and OCR model weights (AIR-06, OWASP LLM04:2026).

Checks every entry declared in `worker/models.json` before Docling or RapidOCR loads any file.
Errors carry a fixed reason word only, never a path or file content.
"""

from __future__ import annotations

import errno
import hashlib
import hmac
import json
import os
import re
import stat
from dataclasses import dataclass
from pathlib import Path
from typing import Final, Literal, TypedDict

MANIFEST_PATH: Final = Path(__file__).resolve().parent.parent / "models.json"
_SHA256_RE: Final = re.compile(r"^[0-9a-f]{64}$")

VerificationReason = Literal[
    "manifest_missing",
    "manifest_invalid",
    "file_missing",
    "symlink_escape",
    "size_mismatch",
    "hash_mismatch",
]


class ModelEntry(TypedDict):
    path: str
    sha256: str
    bytes: int | None


class ModelVerificationError(Exception):
    """Fixed-reason failure raised when the worker model folder fails verification."""

    def __init__(self, reason: VerificationReason) -> None:
        super().__init__(reason)
        self.reason: VerificationReason = reason


@dataclass(frozen=True)
class VerifiedManifest:
    manifest_sha256: str
    file_count: int


def verify_folder(folder: Path, manifest_path: Path = MANIFEST_PATH) -> VerifiedManifest:
    """Verifies every file in `manifest_path` inside `folder`, failing closed on any anomaly."""
    entries = _load_entries(manifest_path)
    root = folder.resolve()
    for entry in entries:
        _verify_entry(folder, root, entry)
    canonical = json.dumps(entries, sort_keys=True, separators=(",", ":")).encode("utf-8")
    return VerifiedManifest(manifest_sha256=hashlib.sha256(canonical).hexdigest(), file_count=len(entries))


def _load_entries(manifest_path: Path) -> list[ModelEntry]:
    try:
        raw_text = manifest_path.read_text(encoding="utf-8")
    except OSError:
        raise ModelVerificationError("manifest_missing") from None
    try:
        loaded: object = json.loads(raw_text)
    except ValueError:
        raise ModelVerificationError("manifest_invalid") from None
    if not isinstance(loaded, list) or not loaded:
        raise ModelVerificationError("manifest_invalid")
    entries: list[ModelEntry] = []
    seen_paths: set[str] = set()
    for item in loaded:
        entry = _parse_entry(item)
        key = entry["path"].casefold()
        if key in seen_paths:
            raise ModelVerificationError("manifest_invalid")
        seen_paths.add(key)
        entries.append(entry)
    return entries


def _parse_entry(item: object) -> ModelEntry:
    if not isinstance(item, dict):
        raise ModelVerificationError("manifest_invalid")
    rel_path = item.get("path")
    sha256 = item.get("sha256")
    if not isinstance(rel_path, str) or not _is_safe_rel_path(rel_path):
        raise ModelVerificationError("manifest_invalid")
    if not isinstance(sha256, str) or _SHA256_RE.fullmatch(sha256) is None:
        raise ModelVerificationError("manifest_invalid")
    size: int | None = None
    if "bytes" in item:
        raw_size = item["bytes"]
        if type(raw_size) is not int or raw_size <= 0:
            raise ModelVerificationError("manifest_invalid")
        size = raw_size
    return {"path": rel_path, "sha256": sha256, "bytes": size}


def _is_safe_rel_path(rel_path: str) -> bool:
    if not rel_path or rel_path.startswith("/") or "\\" in rel_path or ":" in rel_path or "\0" in rel_path:
        return False
    parts = rel_path.split("/")
    return all(part not in {"", ".", ".."} for part in parts)


def _open_regular_nofollow(path: Path) -> int:
    flags = (
        os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0) | getattr(os, "O_BINARY", 0)
    )
    try:
        return os.open(path, flags)
    except OSError as err:
        if err.errno == errno.ELOOP:
            raise ModelVerificationError("symlink_escape") from None
        raise ModelVerificationError("file_missing") from None


def _open_checked_regular(current: Path, expected_bytes: int | None) -> int:
    fd = _open_regular_nofollow(current)
    try:
        opened = os.fstat(fd)
    except OSError:
        os.close(fd)
        raise ModelVerificationError("file_missing") from None
    if not stat.S_ISREG(opened.st_mode):
        os.close(fd)
        raise ModelVerificationError("file_missing")
    if expected_bytes is not None and opened.st_size != expected_bytes:
        os.close(fd)
        raise ModelVerificationError("size_mismatch")
    return fd


def _verify_entry(folder: Path, root: Path, entry: ModelEntry) -> None:
    current = folder
    last_stat: os.stat_result | None = None
    for part in entry["path"].split("/"):
        current = current / part
        try:
            last_stat = current.lstat()
        except OSError:
            raise ModelVerificationError("file_missing") from None
        if stat.S_ISLNK(last_stat.st_mode):
            raise ModelVerificationError("symlink_escape")
    if last_stat is None or not current.resolve().is_relative_to(root):
        raise ModelVerificationError("symlink_escape")
    if not stat.S_ISREG(last_stat.st_mode):
        raise ModelVerificationError("file_missing")
    fd = _open_checked_regular(current, entry["bytes"])
    try:
        file = os.fdopen(fd, "rb")
    except OSError:
        os.close(fd)
        raise ModelVerificationError("file_missing") from None
    try:
        with file:
            actual = hashlib.file_digest(file, "sha256").hexdigest()
    except OSError:
        raise ModelVerificationError("file_missing") from None
    if not hmac.compare_digest(actual, entry["sha256"]):
        raise ModelVerificationError("hash_mismatch")
