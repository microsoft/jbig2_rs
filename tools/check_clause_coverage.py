#!/usr/bin/env python3
"""Validate the complete ITU-T T.88 (08/2018) and T.6 (1988) clause-coverage matrix."""

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import sys

from evidence import load_json


ROOT = Path(__file__).resolve().parents[1]
ALLOWED_DISPOSITIONS = {
    "mapped_normative",
    "parent_container",
    "informative_or_structural",
    "encoder_only_excluded",
    "unsupported_or_not_applicable_profile",
}


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def parse_standard_documents(values):
    documents = {}
    for item in values or ():
        if "=" not in item:
            raise ValueError(f"invalid --standard-document argument (expected ID=PATH): {item}")
        std_id, raw_path = item.split("=", 1)
        documents[std_id] = Path(raw_path)
    return documents


def validate(root, standard_documents=None):
    coverage_path = root / "validation/traceability/clause-coverage.json"
    ledger_path = root / "validation/traceability/requirements.json"
    provenance_path = root / "validation/source-provenance.json"

    coverage = load_json(coverage_path)
    ledger = load_json(ledger_path)
    provenance = load_json(provenance_path)

    if coverage.get("schema_version") != 1:
        raise ValueError("clause-coverage.json requires schema_version 1")
    if coverage.get("normative_approval") is not False:
        raise ValueError("clause-coverage.json must keep normative_approval=false")
    if coverage.get("requirements_ledger_sha256") != digest(ledger_path):
        raise ValueError("stale requirements_ledger_sha256 in clause-coverage.json")

    expected_hashes = {}
    for item in provenance.get("normative_documents", []) + provenance.get("normative_references", []):
        if "document_sha256" in item:
            expected_hashes[item["id"]] = item["document_sha256"]

    standards = {row["id"]: row for row in coverage["standards"]}
    if set(standards) != {"ITU-T T.88 (08/2018)", "ITU-T T.6 (1988)"}:
        raise ValueError("clause-coverage.json must declare both ITU-T T.88 (08/2018) and ITU-T T.6 (1988)")
    for std_id, row in standards.items():
        if row["document_sha256"] != expected_hashes.get(std_id):
            raise ValueError(f"document_sha256 mismatch against source-provenance.json for {std_id}")

    hash_checks = {std_id: False for std_id in standards}
    for std_id, path in (standard_documents or {}).items():
        if std_id not in standards:
            raise ValueError(f"unexpected standard document id: {std_id}")
        if digest(path) != standards[std_id]["document_sha256"]:
            raise ValueError(f"standard document hash mismatch for {std_id}: {path}")
        hash_checks[std_id] = True

    req_by_id = {row["id"]: row for row in ledger["requirements"]}
    entries = coverage["entries"]
    seen = set()
    by_std = Counter()
    by_disp = Counter()
    clause_keys = set()
    for entry in entries:
        std_id = entry["standard"]
        clause = entry["clause"]
        disp = entry["disposition"]
        if std_id not in standards:
            raise ValueError(f"unknown standard in clause-coverage.json: {std_id}")
        if disp not in ALLOWED_DISPOSITIONS:
            raise ValueError(f"unknown disposition for {std_id} {clause}: {disp}")
        key = (std_id, clause)
        if key in seen:
            raise ValueError(f"duplicate clause entry: {std_id} {clause}")
        seen.add(key)
        clause_keys.add(key)
        by_std[std_id] += 1
        by_disp[disp] += 1

    for std_id, row in standards.items():
        if row["entry_count"] != by_std[std_id]:
            raise ValueError(f"entry_count mismatch for {std_id}: declared {row['entry_count']}, actual {by_std[std_id]}")

    for entry in entries:
        std_id = entry["standard"]
        clause = entry["clause"]
        disp = entry["disposition"]
        if disp == "mapped_normative":
            rids = entry.get("requirement_ids", [])
            if not rids:
                raise ValueError(f"mapped_normative clause lacks requirement_ids: {std_id} {clause}")
            for rid in rids:
                if rid not in req_by_id:
                    raise ValueError(f"unknown requirement_id {rid} in {std_id} {clause}")
                if req_by_id[rid]["standard"] != std_id:
                    raise ValueError(f"cross-standard mismatch for {rid} in {std_id} {clause}")
        elif disp == "parent_container":
            children = entry.get("child_clauses", [])
            if not children:
                raise ValueError(f"parent_container clause lacks child_clauses: {std_id} {clause}")
            for child in children:
                if (std_id, child) not in clause_keys:
                    raise ValueError(f"missing child clause {child} referenced by {std_id} {clause}")
        else:
            if not str(entry.get("rationale", "")).strip():
                raise ValueError(f"non-mapped clause lacks rationale: {std_id} {clause}")

    return {
        "status": coverage["status"],
        "normative_approval": False,
        "standards_count": len(standards),
        "total_clause_entries": len(entries),
        "entries_by_standard": dict(sorted(by_std.items())),
        "entries_by_disposition": dict(sorted(by_disp.items())),
        "normative_document_hash_checks": hash_checks,
        "normative_document_hash_checked": all(hash_checks.values()),
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--standard-document", action="append", default=[])
    arguments = parser.parse_args()
    try:
        docs = parse_standard_documents(arguments.standard_document)
        result = validate(ROOT, docs)
    except (OSError, ValueError, KeyError, TypeError) as error:
        print(f"clause coverage validation failed: {error}", file=sys.stderr)
        return 1
    print(json.dumps(result, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
