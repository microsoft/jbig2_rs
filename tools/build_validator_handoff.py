#!/usr/bin/env python3
"""Assemble and replay a hash-bound internal external-validation handoff packet."""

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import sys

from check_clause_coverage import validate as validate_clause_coverage
from check_internal_profile import validate_snapshot
from collect_compiler_inventory import validate_existing as validate_compiler
from collect_proof_mode_inventory import validate_existing as validate_expanded
from collect_reachability import validate_existing as validate_reachability
from evidence import load_json


ROOT = Path(__file__).resolve().parents[1]
HANDOFF_TOOLS = (
    "tools/build_validator_handoff.py",
    "tools/check_clause_coverage.py",
    "tools/collect_reachability.py",
    "tools/collect_compiler_inventory.py",
    "tools/collect_proof_mode_inventory.py",
    "tools/check_internal_profile.py",
    "tools/check_traceability.py",
)
REPRODUCIBLE_COMMANDS = [
    "cargo +1.89.0 fmt --all -- --check",
    "cargo +1.89.0 clippy --all-targets --all-features --locked -- -D warnings",
    "cargo +1.88.0 test --locked",
    "python -B tools/audit_runtime.py",
    "python -B tools/verify_provenance.py",
    "python -B tools/run_coverage.py",
    "cargo verus build --manifest-path verification/Cargo.toml --locked --offline -- --num-threads 4 --rlimit 30 --triggers-mode silent --log vir --log-dir target/verus-expanded-raw --output-json > target/verus-production/cargo-reports.jsons",
    "python -B tools/extract_cargo_verus_report.py --input target/verus-production/cargo-reports.jsons --output target/verification/verus-production.json --compiled-library target/verus-cargo/debug/libjbig2_rs_production.rlib",
    "python -B tools/audit_production_coverage.py --verus-json target/verification/verus-production.json --output target/verification/production-proof-coverage-ci.json --require-complete --require-exact",
    "python -B tools/check_traceability.py --verus-json target/verification/verus-production.json --discover-tests --require-current-scope --output target/traceability/verifier-report.json",
    "python -B tools/collect_compiler_inventory.py --output-dir target/traceability/compiler-inventory",
    "python -B tools/check_internal_profile.py --compiler-inventory target/traceability/compiler-inventory --output target/traceability/internal-profile.json",
    "python -B tools/collect_proof_mode_inventory.py --vir target/verus-expanded-raw/crate.vir --verus-json target/verification/verus-production.json --coverage-json target/verification/production-proof-coverage-ci.json --compiled-library target/verus-cargo/debug/libjbig2_rs_production.rlib --output-dir target/traceability/expanded-verifier",
    "python -B tools/collect_reachability.py --compiler-inventory target/traceability/compiler-inventory --internal-profile target/traceability/internal-profile.json --coverage-json verification/production-proof-coverage.json --output-dir target/traceability/reachability",
    "python -B tools/build_validator_handoff.py --compiler-inventory target/traceability/compiler-inventory --internal-profile target/traceability/internal-profile.json --expanded-inventory target/traceability/expanded-verifier --reachability target/traceability/reachability --verifier-report target/traceability/verifier-report.json --verus-json target/verification/verus-production.json --coverage-json verification/production-proof-coverage.json --compiled-library target/verus-cargo/debug/libjbig2_rs_production.rlib --output-dir target/traceability/validator-handoff",
]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def build_packet(
    root,
    compiler_dir,
    profile_path,
    expanded_dir,
    reachability_dir,
    verifier_report_path,
    verus_json,
    coverage_json,
    compiled_library,
):
    compiler = validate_compiler(root, compiler_dir)
    profile = validate_snapshot(root, compiler_dir, profile_path)
    expanded = validate_expanded(
        root, expanded_dir, verus_json, coverage_json, compiled_library, compiler_dir,
    )
    reachability = validate_reachability(
        root, compiler_dir, profile_path, reachability_dir, coverage_json,
    )
    clause_coverage = validate_clause_coverage(root)
    verifier_report = load_json(verifier_report_path)
    ledger = load_json(root / "validation/traceability/requirements.json")
    dispositions = load_json(root / "verification/proof-dispositions.json")
    attestation = load_json(root / "verification/proof-attestation.json")
    coverage = load_json(coverage_json)

    if verifier_report.get("ledger_sha256") != digest(root / "validation/traceability/requirements.json"):
        raise ValueError("stale verifier-report.json relative to requirements.json")
    if verifier_report.get("requirement_count") != len(ledger["requirements"]):
        raise ValueError("verifier-report requirement count mismatch")

    reach_by_id = {row["id"]: row for row in reachability["records"]}
    matrix = []
    for req in ledger["requirements"]:
        runtime_entries = []
        for fn_id in req["runtime"]:
            reach = reach_by_id.get(fn_id)
            runtime_entries.append({
                "id": fn_id,
                "reachability_stage": reach["stage"] if reach else "unmatched_in_mir",
                "accounting_status": reach["accounting_status"] if reach else None,
            })
        matrix.append({
            "id": req["id"],
            "standard": req["standard"],
            "clause": req["clause"],
            "feature": req["feature"],
            "strength": req["strength"],
            "review": req["review"],
            "models": req["models"],
            "runtime": runtime_entries,
            "functional_evidence_count": len(req["functional_evidence"]),
            "invariant_evidence_count": len(req["invariant_evidence"]),
            "test_count": len(req["tests"]),
            "gap_count": len(req["gaps"]),
        })

    strength_counts = dict(sorted(Counter(row["strength"] for row in matrix).items()))
    review_counts = dict(sorted(Counter(row["review"] for row in matrix).items()))
    readiness = verifier_report["validation_readiness"]
    no_ensures_non_trait = sorted(
        row["id"] for row in readiness["code"]["declarations"]
        if row["contract_surface"] == "no_local_postcondition_surface"
        and row["accounting_status"] == "verified"
    )
    reviewed_limitations = sum(
        1 for row in coverage["functions"] if row["status"] == "reviewed-verifier-limitation"
    )
    if len(dispositions["functions"]) != reviewed_limitations:
        raise ValueError("proof-dispositions.json count disagrees with production-proof-coverage.json")
    return {
        "schema_version": 1,
        "status": "internal_validator_handoff_packet_assembled",
        "ready_for_external_validation": False,
        "normative_approval": False,
        "statement_inventory_qualified": False,
        "public_entry_reachability_qualified": reachability["public_entry_reachability_qualified"],
        "package": profile["package"],
        "proof_package": profile["proof_package"],
        "toolchain": profile["toolchain"],
        "artifacts": {
            "requirements_ledger_sha256": digest(root / "validation/traceability/requirements.json"),
            "clause_coverage_sha256": digest(root / "validation/traceability/clause-coverage.json"),
            "proof_attestation_sha256": digest(root / "verification/proof-attestation.json"),
            "proof_dispositions_sha256": digest(root / "verification/proof-dispositions.json"),
            "production_proof_coverage_sha256": digest(coverage_json),
            "compiler_inventory_report_sha256": digest(compiler_dir / "report.json"),
            "internal_profile_sha256": digest(profile_path),
            "expanded_inventory_report_sha256": digest(expanded_dir / "report.json"),
            "reachability_report_sha256": digest(reachability_dir / "report.json"),
            "verifier_report_sha256": digest(verifier_report_path),
        },
        "tool_bindings": {name: digest(root / name) for name in HANDOFF_TOOLS},
        "summary": {
            "verified_obligations": attestation["result"]["verified_obligations"],
            "verified_production_functions": sum(
                1 for row in coverage["functions"] if row["status"] == "verified"
            ),
            "reviewed_verifier_limitations": reviewed_limitations,
            "exposed_public_api_entries": profile["api_entry_count"],
            "compiler_inventory_counts": compiler["counts"],
            "expanded_verifier_counts": expanded["counts"],
            "reachability_counts": reachability["counts"],
            "contract_surfaces": readiness["code"]["contract_surfaces"],
            "verified_non_trait_without_local_ensures": no_ensures_non_trait,
            "requirement_count": len(matrix),
            "requirement_strengths": strength_counts,
            "requirement_reviews": review_counts,
            "clause_coverage": clause_coverage,
            "feature_decomposition": readiness["statements"]["declared_feature_decomposition"],
        },
        "public_api_entries": [
            {
                "id": entry["id"],
                "category": entry["declaration_surface"]["category"],
                "root_aliases": entry["declaration_surface"]["root_aliases"],
                "file": entry["source_span"]["filename"],
                "line": entry["source_span"]["begin"][0],
                "reachability_stage": reach_by_id.get(entry["id"], {}).get("stage"),
                "accounting_status": reach_by_id.get(entry["id"], {}).get("accounting_status"),
            }
            for entry in profile["declared_api_entries"]
        ],
        "requirement_matrix": matrix,
        "reproducible_commands": REPRODUCIBLE_COMMANDS,
        "unresolved_external_prerequisites": [
            "Independent normative review and approval of project models in specs/ and the 318 provisional requirement records remains external to this repository.",
            "External validator identity, version, input schema, and execution/adjudication rules remain external to this repository.",
        ],
        "claim_boundary": (
            "Self-consistent, SHA-256-bound internal handoff packet over the current single-source "
            "native/Verus tree, compiler MIR inventory, expanded Verus IR inventory, MIR public-entry "
            "reachability graph, and provisional traceability ledger. Does not claim exhaustive "
            "standards statement completeness, full functional correctness, or independent normative approval."
        ),
    }


def render_markdown(packet):
    s = packet["summary"]
    lines = [
        "# External Validation Handoff Summary (Internal Snapshot)",
        "",
        f"- **Package**: `{packet['package']['name']} {packet['package']['version']}` (publish={packet['package']['publish']})",
        f"- **Verus**: `{packet['toolchain']['verus']['version']}` (`{packet['toolchain']['verus']['commit']}`)",
        f"- **Verified obligations**: `{s['verified_obligations']}` (`0` errors), `{s['verified_production_functions']}` verified production functions, `{s['reviewed_verifier_limitations']}` reviewed limitations",
        f"- **Exposed public API entries**: `{s['exposed_public_api_entries']}`",
        f"- **Public-entry MIR reachability qualified**: `{packet['public_entry_reachability_qualified']}`",
        f"- **Requirements**: `{s['requirement_count']}` (`{s['requirement_strengths']}`, reviews=`{s['requirement_reviews']}`)",
        f"- **Ready for external validation**: `{packet['ready_for_external_validation']}` (normative_approval=`{packet['normative_approval']}`)",
        "",
        "## Explicit Declarations by MIR Reachability Stage",
        "",
    ]
    for stage, count in s["reachability_counts"]["explicit_declarations_by_stage"].items():
        lines.append(f"- `{stage}`: {count}")
    lines.extend([
        "",
        "## Unresolved External Prerequisites",
        "",
    ])
    for item in packet["unresolved_external_prerequisites"]:
        lines.append(f"- {item}")
    lines.append("")
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--compiler-inventory", type=Path, required=True)
    parser.add_argument("--internal-profile", type=Path, required=True)
    parser.add_argument("--expanded-inventory", type=Path, required=True)
    parser.add_argument("--reachability", type=Path, required=True)
    parser.add_argument("--verifier-report", type=Path, required=True)
    parser.add_argument("--verus-json", type=Path, required=True)
    parser.add_argument("--coverage-json", type=Path, required=True)
    parser.add_argument("--compiled-library", type=Path, required=True)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--check-existing", action="store_true")
    arguments = parser.parse_args()
    try:
        packet = build_packet(
            ROOT,
            arguments.compiler_inventory,
            arguments.internal_profile,
            arguments.expanded_inventory,
            arguments.reachability,
            arguments.verifier_report,
            arguments.verus_json,
            arguments.coverage_json,
            arguments.compiled_library,
        )
        json_path = arguments.output_dir / "handoff.json"
        md_path = arguments.output_dir / "handoff.md"
        if arguments.check_existing:
            existing = load_json(json_path)
            if existing != packet or md_path.read_text() != render_markdown(packet):
                raise ValueError("stale or altered validator handoff packet")
        else:
            arguments.output_dir.mkdir(parents=True, exist_ok=True)
            json_path.write_text(json.dumps(packet, indent=2) + "\n")
            md_path.write_text(render_markdown(packet))
    except (OSError, ValueError, KeyError, TypeError) as error:
        print(f"validator handoff failed: {error}", file=sys.stderr)
        return 1
    print(json.dumps({
        "status": packet["status"],
        "ready_for_external_validation": packet["ready_for_external_validation"],
        "public_entry_reachability_qualified": packet["public_entry_reachability_qualified"],
        "requirement_strengths": packet["summary"]["requirement_strengths"],
        "exposed_public_api_entries": packet["summary"]["exposed_public_api_entries"],
    }, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
