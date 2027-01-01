from __future__ import annotations

import base64
import hashlib
import io
import json
import sys
import types
import zipfile
from pathlib import Path
from typing import Any

import pytest
from support import assert_conforms

from kotev_worker import builtin, docling_backend, ocr, parse, rpc, scan_triage


def test_scan_triage_classifies_native_scan_and_garbled_pages() -> None:
    native = scan_triage.classify_page_metrics(
        text="4.1 The contractor shall hold a valid ISO 9001 certificate for the works.",
        image_cover=0.05,
    )
    assert (native.kind, native.needs_full_page_ocr) == ("native", False)

    empty_scan = scan_triage.classify_page_metrics(text="   \n\t ", image_cover=0.0)
    assert (empty_scan.kind, empty_scan.needs_full_page_ocr) == ("scan", True)

    stamped_scan = scan_triage.classify_page_metrics(text="Page 1 of 12", image_cover=0.85)
    assert (stamped_scan.kind, stamped_scan.needs_full_page_ocr) == ("scan", True)

    single_cid = scan_triage.classify_page_metrics(
        text="4.1 The contractor shall supply valves(cid:123) per schedule.",
        image_cover=0.0,
    )
    assert (single_cid.kind, single_cid.needs_full_page_ocr) == ("native", False)

    cid_text = "(cid:12)(cid:44)(cid:88)(cid:91)/cid:102 ok text here now!!"
    garbled_cid = scan_triage.classify_page_metrics(text=cid_text, image_cover=0.0)
    assert (garbled_cid.kind, garbled_cid.needs_full_page_ocr) == ("garbled_text", True)
    assert garbled_cid.garble_ratio >= scan_triage.GARBLE_THRESHOLD

    fffd_text = "\ufffd" * 10 + "abcdefghij" * 2
    garbled_fffd = scan_triage.classify_page_metrics(text=fffd_text, image_cover=0.0)
    assert (garbled_fffd.kind, garbled_fffd.needs_full_page_ocr) == ("garbled_text", True)

    ctrl_text = "\x01\x02\x03\x04\x05" + "normal line\nwith tabs\t"
    garbled_ctrl = scan_triage.classify_page_metrics(text=ctrl_text, image_cover=0.0)
    assert (garbled_ctrl.kind, garbled_ctrl.needs_full_page_ocr) == ("garbled_text", True)

    short_garbled = scan_triage.classify_page_metrics(text="\ufffd\ufffd\ufffdok", image_cover=0.0)
    assert (short_garbled.kind, short_garbled.needs_full_page_ocr) == ("native", False)


def test_ocr_single_and_min_confidence_helpers() -> None:
    assert ocr.single_confidence_percent(None) is None
    assert ocr.single_confidence_percent(float("nan")) is None
    assert ocr.single_confidence_percent(-0.1) is None
    assert ocr.single_confidence_percent(1.1) is None
    assert ocr.single_confidence_percent(0.876) == 88
    assert ocr.min_confidence_percent([float("nan"), 1.2, -0.3]) is None
    assert ocr.min_confidence_percent([0.92, 0.714, float("nan"), 0.85]) == 71


def test_page_builder_tracks_exact_char_offsets_and_block_cap() -> None:
    builder = parse.PageBuilder()
    builder.heading(
        0,
        "ITT 2027",
        "ITT 2027",
        meta=parse.BlockMeta(kind="title", bbox=(0.1, 0.05, 0.9, 0.12), confidence=90),
    )
    builder.body(
        "Clause 4.1",
        meta=parse.BlockMeta(kind="paragraph", bbox=(0.1, 0.2, 0.8, 0.26), confidence=93),
    )
    builder.body(
        "| A | B |\n| - | - |\n| 1 | 2 |",
        meta=parse.BlockMeta(kind="table", bbox=(0.1, 0.3, 0.9, 0.5), confidence=81),
    )
    builder.end_page(readable=True, scanned=True, ocr_used=True, ocr_confidence=87, page_kind="scan")
    page = builder.pages()[0]
    assert page.text is not None
    assert page.ocr_confidence == 87
    assert page.page_kind == "scan"
    assert [page.text[b.char_start : b.char_end] for b in page.blocks] == [
        "ITT 2027",
        "Clause 4.1",
        "| A | B |\n| - | - |\n| 1 | 2 |",
    ]
    assert [b.kind for b in page.blocks] == ["title", "paragraph", "table"]

    capped = parse.PageBuilder()
    for index in range(parse.MAX_PAGE_BLOCKS + 10):
        capped.body(f"p{index}")
    capped.end_page(readable=True)
    assert len(capped.pages()[0].blocks) == parse.MAX_PAGE_BLOCKS


def test_parse_result_v2_fields_conform_to_schema(tmp_path: Path) -> None:
    class RichBackend:
        suffixes = frozenset({".txt"})

        def read(self, _data: bytes, _suffix: str, _until: float) -> parse.Document:
            builder = parse.PageBuilder()
            builder.body(
                "4.1 Valid ISO 9001",
                meta=parse.BlockMeta(kind="paragraph", bbox=(0.1, 0.1, 0.9, 0.2), confidence=94),
            )
            builder.end_page(readable=True, scanned=True, ocr_used=True, ocr_confidence=94, page_kind="scan")
            prov = parse.OcrProvenance(
                engine="rapidocr-onnxruntime",
                model_manifest_sha256="a" * 64,
                languages=("iso:fr",),
                pages_ocr=1,
                mean_confidence=94,
                min_confidence=94,
            )
            return parse.Document(builder.pages(), ocr_confidence=94, ocr_provenance=prov)

    path = tmp_path / "scan.txt"
    path.write_text("4.1 Valid ISO 9001", encoding="utf-8")
    result = parse.parse_file(str(path), [RichBackend()])
    assert_conforms(result, "parse.result.json")
    assert result["ocr_provenance"] is not None
    assert result["ocr_provenance"]["min_confidence"] == 94
    assert result["pages"][0]["page_kind"] == "scan"
    assert result["pages"][0]["ocr_confidence"] == 94
    assert result["pages"][0]["blocks"][0]["bbox"] == [0.1, 0.1, 0.9, 0.2]


def test_normalized_bbox_handles_bottom_left_and_top_left_origins() -> None:
    class FakeBbox:
        def __init__(self, left: float, top: float, right: float, bottom: float, origin: str) -> None:
            self.l = left
            self.t = top
            self.r = right
            self.b = bottom
            self.coord_origin = origin

    class FakeSize:
        width = 200.0
        height = 400.0

    class FakePage:
        size = FakeSize()

    class FakeDoc:
        def __init__(self) -> None:
            self.pages = {1: FakePage()}

    class FakeProv:
        def __init__(self, bbox: FakeBbox) -> None:
            self.bbox = bbox

    class FakeItem:
        def __init__(self, bbox: FakeBbox) -> None:
            self.prov = [FakeProv(bbox)]

    bl = FakeItem(FakeBbox(20.0, 300.0, 100.0, 200.0, "CoordOrigin.BOTTOMLEFT"))
    assert docling_backend._normalized_bbox(bl, FakeDoc(), 1) == (0.1, 0.25, 0.5, 0.5)
    tl = FakeItem(FakeBbox(20.0, 100.0, 100.0, 200.0, "CoordOrigin.TOPLEFT"))
    assert docling_backend._normalized_bbox(tl, FakeDoc(), 1) == (0.1, 0.25, 0.5, 0.5)
    bad = FakeItem(FakeBbox(100.0, 100.0, 100.0, 200.0, "CoordOrigin.TOPLEFT"))
    assert docling_backend._normalized_bbox(bad, FakeDoc(), 1) is None
    bool_box = FakeItem(FakeBbox(True, 100.0, 100.0, 200.0, "CoordOrigin.TOPLEFT"))
    assert docling_backend._normalized_bbox(bool_box, FakeDoc(), 1) is None


def test_render_crop_and_rpc_dispatch(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    png_bytes = b"\x89PNG\r\n\x1a\nfake-crop-bytes"

    class FakeBombError(Exception):
        pass

    class FakeUnidentifiedError(Exception):
        pass

    class FakeResampling:
        LANCZOS = 1

    class FakeCropped:
        def __init__(self, width: int, height: int) -> None:
            self.width = width
            self.height = height

        def resize(self, size: tuple[int, int], _resample: int) -> FakeCropped:
            return FakeCropped(size[0], size[1])

        def close(self) -> None:
            return None

        def save(self, buf: io.BytesIO, *, format: str) -> None:
            assert format == "PNG"
            buf.write(png_bytes)

    class FakeImage:
        n_frames = 1
        size = (2000, 1000)

        def __enter__(self) -> FakeImage:
            return self

        def __exit__(self, *_args: object) -> None:
            return None

        def seek(self, _index: int) -> None:
            return None

        def crop(self, box: tuple[int, int, int, int]) -> FakeCropped:
            left, top, right, bottom = box
            return FakeCropped(right - left, bottom - top)

    class FakeImageModule:
        DecompressionBombError = FakeBombError
        UnidentifiedImageError = FakeUnidentifiedError
        Resampling = FakeResampling
        MAX_IMAGE_PIXELS = 0

        @staticmethod
        def open(_stream: object) -> FakeImage:
            return FakeImage()

    class _FakePilModule(types.ModuleType):
        Image: type[FakeImageModule]

    fake_pil = _FakePilModule("PIL")
    fake_pil.Image = FakeImageModule
    monkeypatch.setitem(sys.modules, "PIL", fake_pil)

    image_path = tmp_path / "scan.png"
    image_path.write_bytes(b"placeholder")
    request = {
        "jsonrpc": "2.0",
        "id": 7,
        "method": "render_crop",
        "params": {"path": str(image_path), "page": 1, "bbox": [0.1, 0.2, 0.9, 0.6], "max_width": 400},
    }
    raw_reply = rpc.handle(json.dumps(request).encode("utf-8"), rpc.methods(()))
    assert raw_reply is not None
    result: Any = raw_reply["result"]
    assert_conforms(result, "render_crop.result.json")
    assert base64.b64decode(result["png_base64"]) == png_bytes
    assert result["sha256"] == hashlib.sha256(png_bytes).hexdigest()
    assert result["width"] == 400
    assert result["height"] == 100

    bad_bbox = {
        "jsonrpc": "2.0",
        "id": 8,
        "method": "render_crop",
        "params": {"path": str(image_path), "page": 1, "bbox": [0.8, 0.2, 0.2, 0.6]},
    }
    err_reply = rpc.handle(json.dumps(bad_bbox).encode("utf-8"), rpc.methods(()))
    assert err_reply is not None
    error_obj = err_reply["error"]
    assert isinstance(error_obj, dict)
    assert error_obj["code"] == rpc.Code.INVALID_PARAMS

    text_path = tmp_path / "doc.txt"
    text_path.write_text("hi", encoding="utf-8")
    with pytest.raises(parse.Refusal) as unsupported:
        docling_backend.render_crop(str(text_path), 1, (0.0, 0.0, 1.0, 1.0))
    assert unsupported.value.reason == "unsupported_format"


def test_pages_document_excludes_unreadable_ocr_pages_and_zip_merges_provenance(tmp_path: Path) -> None:
    pages = docling_backend._Pages(manifest_sha256="a" * 64)
    pages._scores = {2: 0.4}
    pages.add_unread(2, {1: "native", 2: "scan"})
    built = pages.document()
    assert built.ocr_provenance is not None
    assert built.ocr_provenance.pages_ocr == 0
    assert built.ocr_provenance.mean_confidence is None
    assert built.ocr_provenance.engine == "docling"

    merged = builtin._merge_ocr_provenance(
        [
            parse.OcrProvenance("docling", "a" * 64, (), 0, None, None),
            parse.OcrProvenance("rapidocr-onnxruntime", "a" * 64, ("iso:fr",), 2, 80, 70),
            parse.OcrProvenance("rapidocr-onnxruntime", "a" * 64, ("iso:fr",), 1, 95, 95),
        ]
    )
    assert merged is not None
    assert (merged.pages_ocr, merged.mean_confidence, merged.min_confidence) == (3, 85, 70)
    assert merged.model_manifest_sha256 == "a" * 64

    class FakeScanBackend:
        suffixes = frozenset({".pdf"})

        def read(self, _data: bytes, _suffix: str, _until: float) -> parse.Document:
            builder = parse.PageBuilder()
            builder.body(
                "Scanned clause 4.2",
                meta=parse.BlockMeta(kind="paragraph", bbox=(0.1, 0.2, 0.9, 0.3), confidence=84),
            )
            builder.end_page(readable=True, scanned=True, ocr_used=True, ocr_confidence=84, page_kind="scan")
            return parse.Document(
                builder.pages(),
                ocr_confidence=84,
                ocr_provenance=parse.OcrProvenance(
                    engine="rapidocr-onnxruntime",
                    model_manifest_sha256="b" * 64,
                    languages=("iso:fr",),
                    pages_ocr=1,
                    mean_confidence=84,
                    min_confidence=84,
                ),
            )

    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as archive:
        archive.writestr("a_native.txt", "Native text")
        archive.writestr("b_scan.pdf", b"%PDF-fake")
    pack_doc = builtin.read_zip(buf.getvalue(), extra_backends=[FakeScanBackend()])
    assert pack_doc.ocr_confidence == 84
    assert pack_doc.ocr_provenance is not None
    assert (pack_doc.ocr_provenance.pages_ocr, pack_doc.ocr_provenance.min_confidence) == (1, 84)
    scanned_page = pack_doc.pages[1]
    assert scanned_page.heading_path == ("b_scan.pdf",)
    assert (scanned_page.ocr_confidence, scanned_page.page_kind) == (84, "scan")
    assert len(scanned_page.blocks) == 1
    assert scanned_page.blocks[0].bbox == (0.1, 0.2, 0.9, 0.3)

    huge_bbox = {
        "jsonrpc": "2.0",
        "id": 9,
        "method": "render_crop",
        "params": {"path": str(tmp_path / "x.png"), "page": 1, "bbox": [0, 0, 10**400, 1]},
    }
    huge_reply = rpc.handle(json.dumps(huge_bbox).encode("utf-8"), rpc.methods(()))
    assert huge_reply is not None
    huge_err = huge_reply["error"]
    assert isinstance(huge_err, dict)
    assert huge_err["code"] == rpc.Code.INVALID_PARAMS
