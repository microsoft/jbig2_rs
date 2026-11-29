"""Unit tests for the hash-bound external-validation handoff packet assembler."""

import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import build_validator_handoff as handoff


class ValidatorHandoffTests(unittest.TestCase):
    def test_build_packet_binds_hashes_and_preserves_claim_boundaries(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for rel in (
                "validation/traceability/requirements.json",
                "validation/traceability/clause-coverage.json",
                "verification/proof-dispositions.json",
                "verification/proof-attestation.json",
                "verification/production-proof-coverage.json",
                *handoff.HANDOFF_TOOLS,
            ):
                p = root / rel
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_text("{}\n")

            ledger = {
                "requirements": [
                    {
                        "id": "T88-SAMPLE",
                        "standard": "ITU-T T.88 (08/2018)",
                        "clause": "7.2",
                        "feature": "file_header",
                        "strength": "functional_contract",
                        "review": "provisional",
                        "models": ["sample-model"],
                        "runtime": ["sample::decode"],
                        "functional_evidence": [{"runtime": "sample::decode", "section": "ensures", "tokens": ["out.is_ok()"]}],
                        "invariant_evidence": [],
                        "tests": [{"target": "lib", "name": "sample_test"}],
                        "gaps": ["normative review pending"],
                    }
                ]
            }
            (root / "validation/traceability/requirements.json").write_text(json.dumps(ledger))
            (root / "verification/proof-dispositions.json").write_text(json.dumps({"functions": [{"id": "lim1"}]}))
            (root / "verification/proof-attestation.json").write_text(json.dumps({"result": {"verified_obligations": 1797}}))
            (root / "verification/production-proof-coverage.json").write_text(json.dumps({
                "functions": [
                    {"id": "sample::decode", "status": "verified"},
                    {"id": "lim1", "status": "reviewed-verifier-limitation"},
                ],
            }))

            compiler_dir = root / "compiler"
            compiler_dir.mkdir()
            (compiler_dir / "report.json").write_text("{}\n")
            profile_path = root / "internal-profile.json"
            profile_path.write_text("{}\n")
            expanded_dir = root / "expanded"
            expanded_dir.mkdir()
            (expanded_dir / "report.json").write_text("{}\n")
            reach_dir = root / "reach"
            reach_dir.mkdir()
            (reach_dir / "report.json").write_text("{}\n")
            verifier_report_path = root / "verifier-report.json"
            verifier_report = {
                "ledger_sha256": handoff.digest(root / "validation/traceability/requirements.json"),
                "requirement_count": 1,
                "validation_readiness": {
                    "code": {
                        "contract_surfaces": {"local_postcondition_surface": 1},
                        "declarations": [
                            {
                                "id": "sample::decode",
                                "contract_surface": "local_postcondition_surface",
                                "accounting_status": "verified",
                            }
                        ],
                    },
                    "statements": {"declared_feature_decomposition": {"partial": 1}},
                },
            }
            verifier_report_path.write_text(json.dumps(verifier_report))
            verus_json = root / "verus.json"
            verus_json.write_text("{}\n")
            rlib = root / "lib.rlib"
            rlib.write_bytes(b"rlib")

            fake_compiler = {"counts": {"explicit_source_declarations": 1}}
            fake_profile = {
                "package": {"name": "jbig2-decoder", "version": "0.4.0-dev", "publish": False},
                "proof_package": {"name": "jbig2_rs_verification", "rust-version": "1.98.1"},
                "toolchain": {"verus": {"version": "0.2026.10.04.426d8b0", "commit": "abc"}},
                "api_entry_count": 1,
                "declared_api_entries": [
                    {
                        "id": "sample::decode",
                        "source_span": {"filename": "src/sample.rs", "begin": [10, 1]},
                        "declaration_surface": {"category": "root_reexported_function", "root_aliases": ["decode"]},
                    }
                ],
            }
            fake_expanded = {"counts": {"project_functions": 1}}
            fake_reach = {
                "public_entry_reachability_qualified": True,
                "counts": {"explicit_declarations_by_stage": {"public_api_direct_entry": 1}},
                "records": [
                    {"id": "sample::decode", "stage": "public_api_direct_entry", "accounting_status": "verified"}
                ],
            }

            with mock.patch.object(handoff, "validate_compiler", return_value=fake_compiler), \
                 mock.patch.object(handoff, "validate_snapshot", return_value=fake_profile), \
                 mock.patch.object(handoff, "validate_expanded", return_value=fake_expanded), \
                 mock.patch.object(handoff, "validate_reachability", return_value=fake_reach), \
                 mock.patch.object(handoff, "validate_clause_coverage", return_value={"total_clause_entries": 241}):
                packet = handoff.build_packet(
                    root, compiler_dir, profile_path, expanded_dir, reach_dir,
                    verifier_report_path, verus_json,
                    root / "verification/production-proof-coverage.json", rlib,
                )
                self.assertEqual(packet["status"], "internal_validator_handoff_packet_assembled")
                self.assertFalse(packet["ready_for_external_validation"])
                self.assertFalse(packet["normative_approval"])
                self.assertFalse(packet["statement_inventory_qualified"])
                self.assertTrue(packet["public_entry_reachability_qualified"])
                self.assertEqual(packet["summary"]["requirement_strengths"], {"functional_contract": 1})
                self.assertEqual(packet["requirement_matrix"][0]["runtime"][0]["reachability_stage"], "public_api_direct_entry")
                md = handoff.render_markdown(packet)
                self.assertIn("External Validation Handoff Summary", md)
                self.assertIn("public_api_direct_entry", md)

                # Stale verifier-report ledger hash must fail
                verifier_report["ledger_sha256"] = "0" * 64
                verifier_report_path.write_text(json.dumps(verifier_report))
                with self.assertRaisesRegex(ValueError, "stale verifier-report.json"):
                    handoff.build_packet(
                        root, compiler_dir, profile_path, expanded_dir, reach_dir,
                        verifier_report_path, verus_json,
                        root / "verification/production-proof-coverage.json", rlib,
                    )


if __name__ == "__main__":
    unittest.main()
