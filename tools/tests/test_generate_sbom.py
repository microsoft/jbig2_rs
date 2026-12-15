import hashlib
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch


TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

import generate_sbom


COMMIT = "a" * 40
MANIFEST = (
    '[package]\n'
    'name = "jbig2-decoder"\n'
    'version = "0.3.4"\n'
    'license = "MIT"\n'
    'description = "Dependency-free JBIG2 decoder"\n'
)


class GenerateSbomTests(unittest.TestCase):
    def test_builds_deterministic_cyclonedx_sbom_for_zero_dependency_archive(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            manifest = root / "Cargo.toml"
            archive = root / "jbig2-decoder-0.3.4.crate"
            output = root / "jbig2-decoder-0.3.4.cdx.json"
            manifest.write_text(MANIFEST, encoding="utf-8")
            archive.write_bytes(b"synthetic crate bytes")
            digest = hashlib.sha256(b"synthetic crate bytes").hexdigest()
            argv = [
                "generate_sbom.py",
                "--manifest", str(manifest),
                "--archive", str(archive),
                "--tag", "v0.3.4",
                "--commit", COMMIT,
                "--expected-sha256", digest,
                "--output", str(output),
            ]
            with patch.object(sys, "argv", argv):
                self.assertEqual(generate_sbom.main(), 0)
            first = output.read_text(encoding="utf-8")
            with patch.object(sys, "argv", argv):
                self.assertEqual(generate_sbom.main(), 0)
            self.assertEqual(first, output.read_text(encoding="utf-8"))
            sbom = json.loads(first)
            self.assertEqual(sbom["bomFormat"], "CycloneDX")
            self.assertEqual(sbom["specVersion"], "1.5")
            component = sbom["metadata"]["component"]
            self.assertEqual(component["purl"], "pkg:cargo/jbig2-decoder@0.3.4")
            self.assertEqual(component["licenses"], [{"license": {"id": "MIT"}}])
            self.assertEqual(component["hashes"], [{"alg": "SHA-256", "content": digest}])
            self.assertEqual(sbom["components"], [])
            self.assertEqual(sbom["dependencies"], [{"ref": "pkg:cargo/jbig2-decoder@0.3.4", "dependsOn": []}])

    def test_rejects_mismatched_tag_hash_or_unexpected_runtime_dependencies(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            archive = root / "jbig2-decoder-0.3.4.crate"
            archive.write_bytes(b"payload")
            digest = hashlib.sha256(b"payload").hexdigest()
            manifest = {"package": {"name": "jbig2-decoder", "version": "0.3.4", "license": "MIT"}}
            with self.assertRaisesRegex(ValueError, "release tag"):
                generate_sbom.build_sbom(manifest, archive, tag="v0.3.5", commit=COMMIT, expected_sha256=digest)
            with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
                generate_sbom.build_sbom(manifest, archive, tag="v0.3.4", commit=COMMIT, expected_sha256="0" * 64)
            with self.assertRaisesRegex(ValueError, "zero-dependency"):
                generate_sbom.build_sbom(
                    {**manifest, "dependencies": {"foo": "1.0"}},
                    archive,
                    tag="v0.3.4",
                    commit=COMMIT,
                    expected_sha256=digest,
                )


if __name__ == "__main__":
    unittest.main()
