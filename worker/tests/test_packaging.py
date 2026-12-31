from __future__ import annotations

import ast
import json
import re
import sys
import tomllib
import types
from pathlib import Path

import pytest
import smoke_packaged
from support import WORKER_DIR

PILLOW_ADVISORY = "GHSA-rr9w-vmjp-9cg9"
FORBIDDEN_PARTS = frozenset(smoke_packaged.FORBIDDEN_PILLOW_MARKERS)
FORBIDDEN_EXCLUDES = frozenset(smoke_packaged.FORBIDDEN_PILLOW_MODULES)


def _uses_forbidden_name(dotted: str | None) -> bool:
    return dotted is not None and bool(FORBIDDEN_PARTS & set(dotted.lower().split(".")))


def test_kotev_worker_never_imports_pillow_imagemath() -> None:
    hits: list[str] = []
    sources = [*sorted((WORKER_DIR / "kotev_worker").rglob("*.py")), WORKER_DIR / "main.py"]
    for path in sources:
        tree = ast.parse(path.read_text(encoding="utf-8"), filename=str(path))
        for node in ast.walk(tree):
            if isinstance(node, ast.Import):
                hits.extend(
                    f"{path.name}:{node.lineno} {alias.name}"
                    for alias in node.names
                    if _uses_forbidden_name(alias.name)
                )
            elif isinstance(node, ast.ImportFrom) and (
                _uses_forbidden_name(node.module)
                or any(_uses_forbidden_name(alias.name) for alias in node.names)
            ):
                hits.append(f"{path.name}:{node.lineno} from {node.module}")
    assert hits == []


def _spec_excludes(spec_path: Path) -> set[str]:
    tree = ast.parse(spec_path.read_text(encoding="utf-8"), filename=str(spec_path))
    for node in ast.walk(tree):
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id == "Analysis":
            for keyword in node.keywords:
                if keyword.arg == "excludes" and isinstance(keyword.value, ast.List):
                    return {
                        element.value
                        for element in keyword.value.elts
                        if isinstance(element, ast.Constant) and isinstance(element.value, str)
                    }
    raise AssertionError(f"Analysis(excludes=[...]) not found in {spec_path}")


def test_pillow_vex_exclusions_stay_pinned_while_advisory_is_ignored() -> None:
    config = tomllib.loads((WORKER_DIR / "osv-scanner.toml").read_text(encoding="utf-8"))
    ignored_ids = {entry["id"] for entry in config.get("IgnoredVulns", [])}
    if PILLOW_ADVISORY not in ignored_ids:
        return

    vex_path = WORKER_DIR.parent / "docs" / "security" / "vex" / f"{PILLOW_ADVISORY}.cdx.json"
    assert vex_path.is_file()
    vex = json.loads(vex_path.read_text(encoding="utf-8"))
    assert len(vex["vulnerabilities"]) == 1
    vulnerability = vex["vulnerabilities"][0]
    assert vulnerability["id"] == PILLOW_ADVISORY
    assert vulnerability["analysis"]["state"] == "not_affected"
    assert vulnerability["analysis"]["justification"] == "code_not_present"

    assert _spec_excludes(WORKER_DIR / "kotev-worker.spec") >= FORBIDDEN_EXCLUDES


def test_smoke_packaged_rejects_leaked_pillow_imagemath_files(tmp_path: Path) -> None:
    leaked = tmp_path / "_internal" / "PIL" / "_imagingmath.pyd"
    leaked.parent.mkdir(parents=True)
    leaked.write_bytes(b"")

    with pytest.raises(SystemExit, match="_imagingmath"):
        smoke_packaged.assert_no_pillow_imagemath_files(tmp_path)

    leaked.unlink()
    smoke_packaged.assert_no_pillow_imagemath_files(tmp_path)


def _install_fake_pyinstaller(
    monkeypatch: pytest.MonkeyPatch,
    modules: set[str],
    extra_entries: dict[str, tuple[object, ...]] | None = None,
) -> None:
    class FakeEmbeddedArchive:
        def __init__(self) -> None:
            self.toc = dict.fromkeys(modules, (0, 0, 0))

    class FakeCArchiveReader:
        def __init__(self, _path: str) -> None:
            self.toc: dict[str, tuple[object, ...]] = {
                "PYZ.pyz": (0, 0, 0, 0, "z"),
                "data.bin": (0, 0, 0, 0, "b"),
                **(extra_entries or {}),
            }

        def open_embedded_archive(self, name: str) -> FakeEmbeddedArchive:
            assert name == "PYZ.pyz"
            return FakeEmbeddedArchive()

    class FakeReadersModule(types.ModuleType):
        CArchiveReader = FakeCArchiveReader

    readers = FakeReadersModule("PyInstaller.archive.readers")
    archive_pkg = types.ModuleType("PyInstaller.archive")
    root_pkg = types.ModuleType("PyInstaller")
    monkeypatch.setitem(sys.modules, "PyInstaller", root_pkg)
    monkeypatch.setitem(sys.modules, "PyInstaller.archive", archive_pkg)
    monkeypatch.setitem(sys.modules, "PyInstaller.archive.readers", readers)


@pytest.mark.parametrize("binary_name", ["kotev-worker", "kotev.worker"])
def test_smoke_packaged_resolves_exe_suffix_when_binary_missing(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, binary_name: str
) -> None:
    worker = tmp_path / binary_name
    _install_fake_pyinstaller(monkeypatch, {"PIL.Image"})
    with pytest.raises(SystemExit, match="not found"):
        smoke_packaged.assert_no_pillow_imagemath_in_archive(worker)

    (tmp_path / f"{binary_name}.exe").write_bytes(b"")
    smoke_packaged.assert_no_pillow_imagemath_in_archive(worker)


@pytest.mark.parametrize(
    ("modules", "expected"),
    [
        ({"PIL.Image", "PIL.ImageMath"}, "PIL.ImageMath"),
        ({"PIL.Image", "PIL.ImageMath.extra"}, "PIL.ImageMath.extra"),
        ({"PIL.Image", "PIL._imagingmath"}, "PIL._imagingmath"),
        ({"PIL.Image", "pil.imagemath"}, "pil.imagemath"),
        ({"unrelated.module"}, "PIL.Image"),
    ],
)
def test_smoke_packaged_rejects_leaked_or_missing_pyz_modules(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    modules: set[str],
    expected: str,
) -> None:
    worker = tmp_path / "kotev-worker"
    worker.write_bytes(b"")
    _install_fake_pyinstaller(monkeypatch, modules)
    with pytest.raises(SystemExit, match=re.escape(expected)):
        smoke_packaged.assert_no_pillow_imagemath_in_archive(worker)


def test_smoke_packaged_rejects_leaked_non_pyz_archive_entry(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    worker = tmp_path / "kotev-worker"
    worker.write_bytes(b"")
    _install_fake_pyinstaller(
        monkeypatch,
        {"PIL.Image"},
        extra_entries={"PIL/_imagingmath.pyd": (0, 0, 0, 0, "b")},
    )
    with pytest.raises(SystemExit, match=re.escape("PIL/_imagingmath.pyd")):
        smoke_packaged.assert_no_pillow_imagemath_in_archive(worker)
