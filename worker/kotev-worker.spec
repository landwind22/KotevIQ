from pathlib import Path

from PyInstaller.building.api import EXE, PYZ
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
    excludes=["tkinter", "unittest", "pytest"],
    noarchive=False,
)

pyz = PYZ(a.pure)

exe = EXE(
    pyz,
    a.scripts,
    a.binaries,
    a.datas,
    [],
    name="kotev-worker",
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    upx=False,
    runtime_tmpdir=None,
    console=True,
)
