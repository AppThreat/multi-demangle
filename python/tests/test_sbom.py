"""The SBOM of the vendored Swift sources has to follow vendor/swift/SYNC.md."""

import json
import runpy
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SBOM = ROOT / "sbom" / "vendored-swift.cdx.json"


def test_vendored_swift_sbom_matches_sync_log():
    generator = runpy.run_path(str(ROOT / "scripts" / "generate-swift-sbom.py"))
    sync_text = (ROOT / "vendor" / "swift" / "SYNC.md").read_text(encoding="utf-8")
    assert SBOM.read_text(encoding="utf-8") == generator["render"](sync_text), (
        "run scripts/generate-swift-sbom.py"
    )


def test_vendored_swift_sbom_is_reproducible():
    document = json.loads(SBOM.read_text(encoding="utf-8"))
    assert "serialNumber" not in document
    assert "timestamp" not in document["metadata"]
