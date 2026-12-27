from pathlib import Path

from PyInstaller.building.api import COLLECT, EXE, PYZ
from PyInstaller.building.build_main import Analysis

root = Path(SPECPATH)
schemas = [(str(p), "schema") for p in sorted((root / "schema").glob("*.json"))]

a = Analysis(
    [str(root / "main.py")],
    pathex=[str(root)],
    binaries=[],
    datas=schemas,
    hiddenimports=[
        "kotev_worker.builtin",
        "kotev_worker.docling_backend",
        "kotev_worker.docx",
        "kotev_worker.parse",
        "kotev_worker.pii",
        "kotev_worker.rpc",
    ],
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    # Pillow ships with Docling and OCR. Its ImageMath has a known crash, and nothing here uses it
    # (docs/security/vex/GHSA-rr9w-vmjp-9cg9.cdx.json), so the bundle leaves it out.
    excludes=["tkinter", "unittest", "pytest", "PIL.ImageMath", "PIL._imagingmath"],
    noarchive=False,
)

pyz = PYZ(a.pure)

exe = EXE(
    pyz,
    a.scripts,
    [],
    exclude_binaries=True,
    name="kotev-worker",
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    upx=False,
    console=True,
)

coll = COLLECT(
    exe,
    a.binaries,
    a.datas,
    strip=False,
    upx=False,
    name="kotev-worker",
)
