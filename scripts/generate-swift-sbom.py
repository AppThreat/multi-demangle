#!/usr/bin/env python3
"""Writes the CycloneDX SBOM of the vendored Swift demangler.

Maturin lists the Rust crates in a wheel's SBOM but knows nothing about the C++
sources under vendor/swift that build.rs compiles. This script describes them
from the sync-metadata block at the bottom of vendor/swift/SYNC.md. Maturin
adds the file to each wheel through [tool.maturin.sbom] in pyproject.toml.

The output depends only on SYNC.md: it has no timestamp or serial number.
"""

import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SYNC_DOC = ROOT / "vendor" / "swift" / "SYNC.md"
OUTPUT = ROOT / "sbom" / "vendored-swift.cdx.json"

# (metadata key prefix, repository, licence expression, description)
COMPONENTS = (
    (
        "swift",
        "swift",
        "Apache-2.0 WITH Swift-exception",
        "Swift demangler sources vendored in vendor/swift",
    ),
    (
        "llvm",
        "llvm-project",
        "Apache-2.0 WITH LLVM-exception",
        "LLVM headers vendored in vendor/swift from the Swift fork of LLVM",
    ),
)


def read_metadata(text):
    """Returns the key and value pairs of the sync-metadata block."""
    block = re.search(r"^<!-- sync-metadata\n(.*?)^-->$", text, re.M | re.S)
    if block is None:
        raise ValueError("no sync-metadata block in SYNC.md")
    pairs = (line.split(":", 1) for line in block.group(1).splitlines())
    return {key.strip(): value.strip() for key, value in pairs}


def component(metadata, prefix, repository, licence, description):
    ref = metadata.get(f"{prefix}-ref", "")
    commit = metadata.get(f"{prefix}-commit", "")
    tag = re.fullmatch(r"swift-([0-9][0-9.]*)-RELEASE", ref)
    if tag is None or not re.fullmatch(r"[0-9a-f]{40}", commit):
        raise ValueError(f"unexpected {prefix}-ref or {prefix}-commit in SYNC.md")
    url = f"https://github.com/swiftlang/{repository}"
    purl = f"pkg:github/swiftlang/{repository}@{ref}"
    return {
        "type": "library",
        "bom-ref": purl,
        "group": "swiftlang",
        "name": repository,
        "version": tag.group(1),
        "description": description,
        "licenses": [{"expression": licence}],
        "purl": purl,
        "externalReferences": [{"type": "vcs", "url": url}],
        "pedigree": {"commits": [{"uid": commit, "url": f"{url}/commit/{commit}"}]},
    }


def render(sync_text):
    """Returns the SBOM document for the given SYNC.md content."""
    metadata = read_metadata(sync_text)
    components = [component(metadata, *spec) for spec in COMPONENTS]
    swift, llvm = (c["bom-ref"] for c in components)
    root = "multi-demangle-vendored-swift"
    document = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {
            "component": {"type": "library", "bom-ref": root, "name": root}
        },
        "components": components,
        "dependencies": [
            {"ref": root, "dependsOn": [swift]},
            {"ref": swift, "dependsOn": [llvm]},
            {"ref": llvm},
        ],
    }
    return json.dumps(document, indent=2) + "\n"


def main():
    OUTPUT.parent.mkdir(exist_ok=True)
    OUTPUT.write_text(
        render(SYNC_DOC.read_text(encoding="utf-8")), encoding="utf-8", newline="\n"
    )


if __name__ == "__main__":
    main()
