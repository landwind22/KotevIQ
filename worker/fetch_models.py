"""Downloads the models that read PDFs and scans into `models/`, for a build or a test run.

`models.json` names each file, its address and its SHA-256. The packaged worker carries the files, so
the app itself never downloads one. A file that is already there and correct is kept, and a download
that was cut short goes on where it stopped.
"""

from __future__ import annotations

import hashlib
import http.client
import json
import sys
import time
import urllib.request
from pathlib import Path
from typing import Final, NotRequired, TypedDict

HERE: Final = Path(__file__).resolve().parent
TRIES: Final = 10
CHUNK: Final = 1 << 20


class ModelFile(TypedDict):
    path: str
    url: str
    sha256: str
    bytes: NotRequired[int]


def sha256(path: Path) -> str:
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def fetch(model: ModelFile, folder: Path) -> None:
    target = folder / model["path"]
    expected_bytes = model.get("bytes")
    if (
        target.is_file()
        and (expected_bytes is None or target.stat().st_size == expected_bytes)
        and sha256(target) == model["sha256"]
    ):
        return
    target.parent.mkdir(parents=True, exist_ok=True)
    part = target.with_name(f"{target.name}.part")
    for attempt in range(1, TRIES + 1):
        try:
            download(model["url"], part)
            break
        except (OSError, http.client.HTTPException) as error:
            if attempt == TRIES:
                raise
            print(f"{model['path']}: {type(error).__name__}, trying again", file=sys.stderr)
            time.sleep(attempt)
    if expected_bytes is not None and part.stat().st_size != expected_bytes:
        actual_bytes = part.stat().st_size
        part.unlink()
        raise SystemExit(f"{model['path']}: size is {actual_bytes}, not {expected_bytes}")
    found = sha256(part)
    if found != model["sha256"]:
        part.unlink()
        raise SystemExit(f"{model['path']}: SHA-256 is {found}, not {model['sha256']}")
    part.replace(target)
    print(f"{model['path']}: {target.stat().st_size} bytes")


def download(url: str, part: Path) -> None:
    if not url.startswith("https://"):
        raise SystemExit(f"not an https address: {url}")
    have = part.stat().st_size if part.exists() else 0
    request = urllib.request.Request(url, headers={"Range": f"bytes={have}-"} if have else {})  # noqa: S310
    with urllib.request.urlopen(request, timeout=60) as reply:  # noqa: S310  # nosec B310
        resumed = reply.status == http.client.PARTIAL_CONTENT
        expected = int(reply.headers["Content-Length"]) + (have if resumed else 0)
        with part.open("ab" if resumed else "wb") as file:
            while block := reply.read(CHUNK):
                file.write(block)
    if part.stat().st_size != expected:
        raise http.client.IncompleteRead(b"", expected - part.stat().st_size)


def main() -> None:
    models: list[ModelFile] = json.loads((HERE / "models.json").read_text(encoding="utf-8"))
    for model in models:
        fetch(model, HERE / "models")


if __name__ == "__main__":
    main()
