"""Unit tests for ITU-T T.88 (08/2018) and T.6 (1988) clause-coverage validation."""

import copy
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_clause_coverage as cc


class ClauseCoverageTests(unittest.TestCase):
    def test_repository_clause_coverage_passes(self):
        result = cc.validate(cc.ROOT)
        self.assertEqual(result["status"], "complete_clause_level_enumeration_provisional")
        self.assertFalse(result["normative_approval"])
        self.assertEqual(result["standards_count"], 2)
        self.assertGreaterEqual(result["entries_by_standard"]["ITU-T T.88 (08/2018)"], 220)
        self.assertGreaterEqual(result["entries_by_standard"]["ITU-T T.6 (1988)"], 16)
        self.assertGreater(result["entries_by_disposition"]["mapped_normative"], 140)

    def test_rejects_stale_ledger_hash_unknown_requirement_and_missing_child(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for rel in (
                "validation/traceability/clause-coverage.json",
                "validation/traceability/requirements.json",
                "validation/source-provenance.json",
            ):
                dst = root / rel
                dst.parent.mkdir(parents=True, exist_ok=True)
                dst.write_bytes((cc.ROOT / rel).read_bytes())

            # Baseline passes
            cc.validate(root)

            # Tamper requirements ledger hash
            cov_path = root / "validation/traceability/clause-coverage.json"
            base = json.loads(cov_path.read_text())
            bad_hash = copy.deepcopy(base)
            bad_hash["requirements_ledger_sha256"] = "0" * 64
            cov_path.write_text(json.dumps(bad_hash))
            with self.assertRaisesRegex(ValueError, "stale requirements_ledger_sha256"):
                cc.validate(root)

            # Unknown requirement id
            bad_req = copy.deepcopy(base)
            mapped = next(e for e in bad_req["entries"] if e["disposition"] == "mapped_normative")
            mapped["requirement_ids"].append("T88-DOES-NOT-EXIST")
            cov_path.write_text(json.dumps(bad_req))
            with self.assertRaisesRegex(ValueError, "unknown requirement_id"):
                cc.validate(root)

            # Missing child clause
            bad_child = copy.deepcopy(base)
            parent = next(e for e in bad_child["entries"] if e["disposition"] == "parent_container")
            parent["child_clauses"].append("99.99")
            cov_path.write_text(json.dumps(bad_child))
            with self.assertRaisesRegex(ValueError, "missing child clause"):
                cc.validate(root)

            # Wrong PDF hash when --standard-document supplied
            cov_path.write_text(json.dumps(base))
            fake_pdf = root / "fake.pdf"
            fake_pdf.write_bytes(b"not a real standard pdf")
            with self.assertRaisesRegex(ValueError, "standard document hash mismatch"):
                cc.validate(root, {"ITU-T T.88 (08/2018)": fake_pdf})


if __name__ == "__main__":
    unittest.main()
