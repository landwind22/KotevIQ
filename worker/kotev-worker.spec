import importlib.util
from pathlib import Path

from PyInstaller.building.api import COLLECT, EXE, PYZ
from PyInstaller.building.build_main import Analysis
from PyInstaller.utils.hooks import collect_data_files, collect_dynamic_libs, collect_submodules, copy_metadata

root = Path(SPECPATH)
schemas = [(str(p), "schema") for p in sorted((root / "schema").glob("*.json"))]
manifest = [(str(root / "models.json"), ".")]
# From fetch_models.py. A build without them, such as one without Docling, does not open PDFs.
models = [(str(root / "models"), "models")] if (root / "models").is_dir() else []

# Docling finds its stages through its package metadata, and it and RapidOCR load modules and data files by
# name. PyInstaller sees none of that in the imports.
reader_files, reader_modules, reader_libraries = [], [], []
if importlib.util.find_spec("docling") is not None:
    for package in ("docling", "docling-slim", "docling-core", "docling-parse", "rapidocr"):
        reader_files += copy_metadata(package)
    for package in ("docling_core", "docling_ibm_models", "docling_parse", "kernels", "latex2mathml", "rapidocr"):
        reader_files += collect_data_files(package)
    for package in ("docling.models", "docling.backend", "docling_ibm_models.tableformer", "rapidocr"):
        reader_modules += collect_submodules(package, on_error="ignore")
    # torchvision opens its own library by path.
    reader_libraries += collect_dynamic_libs("torchvision", search_patterns=["*.so", "*.dll", "*.pyd", "*.dylib"])

a = Analysis(
    [str(root / "main.py")],
    pathex=[str(root)],
    binaries=reader_libraries,
    datas=schemas + manifest + models + reader_files,
    hiddenimports=[
        "kotev_worker.builtin",
        "kotev_worker.docling_backend",
        "kotev_worker.docx",
        "kotev_worker.parse",
        "kotev_worker.pii",
        "kotev_worker.rpc",
        "kotev_worker.scan_triage",
        "kotev_worker.verify_models",
        *reader_modules,
    ],
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    # torch imports unittest when it starts, so that one stays in.
    # Pillow ships with Docling and OCR. Its ImageMath has a known crash, and nothing here uses it
    # (docs/security/vex/GHSA-rr9w-vmjp-9cg9.cdx.json), so the bundle leaves it out.
    excludes=["tkinter", "pytest", "PIL.ImageMath", "PIL._imagingmath"],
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
