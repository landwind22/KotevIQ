"""Prints the name, version, licence and licence texts of each installed Python package, as JSON.

scripts/third-party-notices.mjs reads it. Run it in the environment that the worker is packed from.
"""

import json
import re
import sys
import sysconfig
from importlib.metadata import Distribution, distributions
from pathlib import Path

LONGEST_NAME = 100
LICENCE_FILE = re.compile(r"^(licen[cs]e|copying|notice|copyright|authors)", re.IGNORECASE)


def texts(dist: Distribution) -> list[str]:
    """The licence files that a wheel puts beside its metadata, and any that it names in it."""
    named = set(dist.metadata.get_all("License-File") or [])
    found = []
    for file in dist.files or []:
        in_metadata = any(part.endswith(".dist-info") for part in file.parts)
        if in_metadata and (LICENCE_FILE.match(file.name) or file.name in named or "licenses" in file.parts):
            found.append(Path(str(dist.locate_file(file))).read_text(encoding="utf-8", errors="replace"))
    return found


def licence(dist: Distribution) -> str:
    """The licence as the package states it: an SPDX expression, a short text or a classifier."""
    expression = dist.metadata.get("License-Expression")
    if expression:
        return expression
    stated = dist.metadata.get("License") or ""  # Some packages put the whole text here.
    if stated and "\n" not in stated and len(stated) < LONGEST_NAME:
        return stated
    classifiers = dist.metadata.get_all("Classifier") or []
    names = [c.split(" :: ")[-1] for c in classifiers if c.startswith("License :: ")]
    # A slash in a classifier, as in "Other/Proprietary License", leaves no choice.
    return " AND ".join(name.replace("/", " or ") for name in names)


def interpreter() -> dict[str, object]:
    """Python itself, which the packaged worker holds."""
    places = [Path(sysconfig.get_path("stdlib")) / "LICENSE.txt", Path(sys.base_prefix) / "LICENSE.txt"]
    found = [p.read_text(encoding="utf-8", errors="replace") for p in places if p.is_file()][:1]
    version = ".".join(str(part) for part in sys.version_info[:3])
    return {"name": "Python", "version": version, "licence": "PSF-2.0", "texts": found}


def main() -> None:
    """Writes the list to standard output."""
    packages = [
        {"name": d.metadata["Name"], "version": d.version, "licence": licence(d), "texts": texts(d)}
        for d in distributions()
    ]
    json.dump([interpreter(), *packages], sys.stdout)


if __name__ == "__main__":
    main()
