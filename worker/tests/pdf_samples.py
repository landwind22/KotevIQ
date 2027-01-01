"""Small tender PDFs, written by hand, for the tests of the Docling backend."""

from __future__ import annotations

import io
from typing import Any

A4 = (595, 842)
Line = tuple[int, int, int, str]  # x, y from the foot of the page, size, text


def typed(pages: list[list[Line]], drawing: str = "") -> bytes:
    """A PDF with a text layer. `drawing` holds path operators, such as the rules of a table."""
    kids = " ".join(f"{4 + 2 * n} 0 R" for n in range(len(pages)))
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        f"<< /Type /Pages /Count {len(pages)} /Kids [{kids}] >>".encode(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    ]
    for n, lines in enumerate(pages):
        content = drawing.encode() + b"".join(_show(line) for line in lines)
        page = (
            f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {A4[0]} {A4[1]}]"
            f" /Resources << /Font << /F1 3 0 R >> >> /Contents {5 + 2 * n} 0 R >>"
        )
        objects += [page.encode(), b"<< /Length %d >>\nstream\n%s\nendstream" % (len(content), content)]
    out = io.BytesIO(b"%PDF-1.7\n")
    out.seek(0, io.SEEK_END)
    offsets = []
    for number, body in enumerate(objects, start=1):
        offsets.append(out.tell())
        out.write(b"%d 0 obj\n%s\nendobj\n" % (number, body))
    xref = out.tell()
    out.write(b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1))
    out.write(b"".join(b"%010d 00000 n \n" % offset for offset in offsets))
    out.write(b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, xref))
    return out.getvalue()


def locked(pdf: bytes) -> bytes:
    """The same file, saying that it opens only with a password."""
    key = b"<" + b"5a" * 32 + b">"
    encrypt = b"/ID [<00> <00>] /Encrypt << /Filter /Standard /V 1 /R 2 /P -4 /O %s /U %s >>" % (key, key)
    return pdf.replace(b"/Root 1 0 R", b"/Root 1 0 R " + encrypt)


def _show(line: Line) -> bytes:
    x, y, size, text = line
    escaped = text.replace("\\", r"\\").replace("(", r"\(").replace(")", r"\)").encode("cp1252")
    return b"BT /F1 %d Tf %d %d Td (%s) Tj ET\n" % (size, x, y, escaped)


def grid(xs: list[int], ys: list[int]) -> str:
    """The ruled lines of a table, as path operators."""
    across = [f"{xs[0]} {y} m {xs[-1]} {y} l S\n" for y in ys]
    down = [f"{x} {ys[0]} m {x} {ys[-1]} l S\n" for x in xs]
    return "".join(across + down)


def images(pdf: bytes, dpi: int = 200) -> list[Any]:
    import pypdfium2  # noqa: PLC0415 - comes with Docling

    return [page.render(scale=dpi / 72).to_pil().convert("L") for page in pypdfium2.PdfDocument(pdf)]


def scanned(pdf: bytes) -> bytes:
    """The same pages as pictures, as an office scanner saves them, with no text layer."""
    return pictures(images(pdf))


def degraded_scan(pdf: bytes, *, angle: float = 1.5) -> bytes:
    """The same pages skewed and faded without a text layer, like a worn office photocopy."""
    fade = [min(255, round(shade * 0.85 + 24)) for shade in range(256)]
    pages = [page.rotate(angle, expand=False, fillcolor=255).point(fade) for page in images(pdf)]
    return pictures(pages)


def photocopy_scan(pdf: bytes, *, angle: float = 2.0) -> bytes:
    """Skewed, faded pages with light speckle noise resembling a low-quality office photocopy."""
    from PIL import Image, ImageChops  # noqa: PLC0415 - comes with Docling

    fade = [min(255, round(shade * 0.82 + 28)) for shade in range(256)]
    noisy_pages = []
    for page in images(pdf):
        rotated = page.rotate(angle, expand=False, fillcolor=255).point(fade)
        speckle = Image.effect_noise(rotated.size, 40).point(lambda v: 255 if v > 35 else 180)
        noisy = ImageChops.darker(rotated, speckle)
        assert noisy.tobytes() != rotated.tobytes(), "photocopy speckle must alter pixels"
        noisy_pages.append(noisy)
    return pictures(noisy_pages)


def borderless_table_pdf() -> bytes:
    """A single-page PDF with aligned BOQ columns and no ruled grid lines."""
    rows = [
        ("Item", "Description", "Quantity"),
        ("1", "Flange gasket, 12 inch", "120"),
        ("2", "Check valve", "14"),
        ("3", "Temperature gauge", "32"),
    ]
    xs, ys = [72, 140, 380], [700, 670, 640, 610]
    lines: list[Line] = [(72, 770, 11, "The supplier shall deliver the borderless schedule below.")]
    lines += [
        (x, y, 11, cell) for y, row in zip(ys, rows, strict=True) for x, cell in zip(xs, row, strict=True)
    ]
    return typed([lines])


def pictures(pages: list[Any], dpi: int = 200) -> bytes:
    out = io.BytesIO()
    pages[0].save(out, "PDF", save_all=True, append_images=pages[1:], resolution=dpi)
    return out.getvalue()
