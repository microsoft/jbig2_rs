#!/usr/bin/env python3
"""Compute deterministic MIR-derived public-entry reachability over the native library."""

import argparse
from collections import Counter, defaultdict, deque
import hashlib
import json
from pathlib import Path
import re
import sys

from check_internal_profile import validate_snapshot
from collect_compiler_inventory import validate_existing as validate_compiler
from evidence import load_json


ROOT = Path(__file__).resolve().parents[1]
PUBLIC_TRAIT_ROOTS = {"Clone", "Debug", "Default", "Display", "Error", "From", "PartialEq"}
TOOLS = (
    "tools/collect_reachability.py",
    "tools/collect_compiler_inventory.py",
    "tools/compiler_inventory.py",
    "tools/check_internal_profile.py",
    "tools/evidence.py",
)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def parse_mir_units(mir_text):
    """Extract top-level fn and const MIR bodies from rustc --emit=mir output."""
    functions = {}
    constants = {}
    kind = None
    name = None
    lines = []

    def flush():
        nonlocal kind, name, lines
        if name is not None:
            body = "\n".join(lines)
            if kind == "fn":
                functions[name] = body
            elif kind == "const":
                constants[name] = body
        kind = None
        name = None
        lines = []

    for line in mir_text.splitlines():
        if not line.startswith(" "):
            if line.startswith("fn ") and "(" in line:
                flush()
                kind = "fn"
                name = line[3:line.index("(")].strip()
                lines = [line]
                continue
            if line.startswith("const ") and ":" in line:
                flush()
                if line.rstrip().endswith("{"):
                    kind = "const"
                    name = line[6:line.index(":")].strip()
                    lines = [line]
                continue
            if line.startswith("static ") and ":" in line and line.rstrip().endswith("{"):
                flush()
                kind = "const"
                name = line[7:line.index(":")].strip()
                lines = [line]
                continue
        if name is not None:
            lines.append(line)
            if line == "}":
                flush()
    flush()
    return functions, constants


def split_top_level_segments(path):
    """Split a Rust MIR path by '::' only at angle-bracket depth 0."""
    segments, current, depth = [], [], 0
    index = 0
    while index < len(path):
        char = path[index]
        if char == "<":
            depth += 1
            current.append(char)
            index += 1
        elif char == ">":
            depth = max(0, depth - 1)
            current.append(char)
            index += 1
        elif depth == 0 and path[index:index + 2] == "::":
            segments.append("".join(current))
            current = []
            index += 2
        else:
            current.append(char)
            index += 1
    if current:
        segments.append("".join(current))
    return segments


def base_type_short(type_text):
    """Extract the unqualified base type name from a MIR type expression."""
    text = type_text.strip()
    while True:
        if text.startswith("&"):
            text = text[1:].strip()
        elif text.startswith("mut "):
            text = text[4:].strip()
        elif text.startswith("'"):
            updated = re.sub(r"^'\w+\s*", "", text)
            if updated == text:
                break
            text = updated
        else:
            break
    angle = text.find("<")
    if angle != -1:
        text = text[:angle]
    return text.strip().split("::")[-1]


def extract_from_residual_pair(callee):
    """Extract (DstErr, SrcErr) from a MIR Result::from_residual call."""
    if "::from_residual" not in callee or "FromResidual<" not in callee:
        return None
    match = re.match(r"^<(.+)\s+as\s+std::ops::FromResidual<(.+)>>::from_residual$", callee)
    if match is None:
        return None

    def result_error(expr):
        pos = expr.find("Result<")
        if pos == -1:
            return None
        inner = expr[pos + len("Result<"):]
        if inner.endswith(">"):
            inner = inner[:-1]
        depth, comma = 0, -1
        for idx, ch in enumerate(inner):
            if ch in "<([":
                depth += 1
            elif ch in ">)]":
                depth -= 1
            elif ch == "," and depth == 0:
                comma = idx
                break
        if comma == -1:
            return None
        return base_type_short(inner[comma + 1:])

    dst = result_error(match.group(1))
    src = result_error(match.group(2))
    if dst and src and dst != src:
        return (dst, src)
    return None


def build_symbol_index(records, mir_functions):
    by_free_fn = defaultdict(list)
    by_type_method = defaultdict(list)
    by_trait_method = defaultdict(list)
    by_from_pair = defaultdict(list)
    by_trait_only = defaultdict(list)

    for rec in records:
        mid = rec.get("mir_identity")
        if not mid or mid not in mir_functions:
            continue
        method = rec.get("name")
        if not method:
            continue
        parts = rec["id"].split("::")
        impl_trait = rec.get("impl_trait")
        if "<impl at " not in mid and "::{closure" not in mid:
            by_free_fn[mid].append(mid)
        if len(parts) >= 2:
            owner_short = parts[-2]
            if impl_trait:
                trait_short = impl_trait.split("<")[0].split("::")[-1]
                by_trait_method[(owner_short, trait_short, method)].append(mid)
                by_trait_only[(trait_short, method)].append(mid)
                from_match = re.fullmatch(r"From<(\w+)>", impl_trait)
                if from_match and method == "from":
                    by_from_pair[(owner_short, from_match.group(1))].append(mid)
            else:
                by_type_method[(owner_short, method)].append(mid)
    return by_free_fn, by_type_method, by_trait_method, by_from_pair, by_trait_only


def resolve_callee(callee, index):
    by_free_fn, by_type_method, by_trait_method, by_from_pair, by_trait_only = index
    callee = callee.strip()
    if not callee or callee[0] in "\"'-0123456789":
        return []
    pair = extract_from_residual_pair(callee)
    if pair is not None:
        return by_from_pair.get(pair, [])
    if callee.startswith(("std::", "core::", "alloc::")):
        return []
    segments = split_top_level_segments(callee)
    clean_segments = [
        seg for seg in segments
        if not (seg.startswith("<") and seg.endswith(">")
                and not seg.startswith("<impl ") and " as " not in seg)
    ]
    if not clean_segments:
        return []
    joined = "::".join(clean_segments)
    if joined in by_free_fn:
        return by_free_fn[joined]
    method = clean_segments[-1]
    if len(clean_segments) >= 2:
        prev = clean_segments[-2]
        if prev.startswith("<impl ") and prev.endswith(">"):
            owner = base_type_short(prev[len("<impl "):-1])
            return by_type_method.get((owner, method), [])
        if prev.startswith("<") and prev.endswith(">") and " as " in prev:
            inner = prev[1:-1]
            depth, split_at = 0, -1
            for idx, ch in enumerate(inner):
                if ch == "<":
                    depth += 1
                elif ch == ">":
                    depth -= 1
                elif depth == 0 and inner[idx:idx + 4] == " as ":
                    split_at = idx
                    break
            if split_at != -1:
                lhs = base_type_short(inner[:split_at])
                rhs_full = inner[split_at + 4:].strip()
                trait_short = base_type_short(rhs_full)
                if trait_short == "From" and "<" in rhs_full:
                    arg = base_type_short(rhs_full[rhs_full.find("<") + 1:rhs_full.rfind(">")])
                    if (lhs, arg) in by_from_pair:
                        return by_from_pair[(lhs, arg)]
                hits = by_trait_method.get((lhs, trait_short, method), [])
                if hits:
                    return hits
                if trait_short == "PageSink":
                    return by_trait_only.get((trait_short, method), [])
        owner = base_type_short(prev)
        if (owner, method) in by_type_method:
            return by_type_method[(owner, method)]
    return []


def extract_body_edges(body, index, extra_edges=()):
    edges = set(extra_edges)
    for match in re.finditer(r"val:\s*Value\(([^\n]+)\)\s*\}", body):
        edges.update(resolve_callee(match.group(1), index))
    return sorted(edges)


def bfs_witnesses(roots, graph):
    witnesses = {}
    queue = deque()
    for root in sorted(set(roots)):
        witnesses[root] = [root]
        queue.append(root)
    while queue:
        current = queue.popleft()
        for nxt in graph.get(current, ()):
            if nxt not in witnesses:
                witnesses[nxt] = witnesses[current] + [nxt]
                queue.append(nxt)
    return witnesses


def compute_reachability(compiler_report, internal_profile, mir_text, coverage=None):
    mir_functions, mir_constants = parse_mir_units(mir_text)
    records = compiler_report["records"]
    index = build_symbol_index(records, mir_functions)

    closures_by_parent = defaultdict(list)
    for mid in mir_functions:
        if "::{closure" in mid:
            parent = mid.rsplit("::{closure", 1)[0]
            closures_by_parent[parent].append(mid)

    graph = {
        mid: extract_body_edges(body, index, closures_by_parent.get(mid, ()))
        for mid, body in mir_functions.items()
    }
    const_targets = set()
    for body in mir_constants.values():
        const_targets.update(extract_body_edges(body, index))

    api_entry_ids = {entry["id"] for entry in internal_profile["declared_api_entries"]}
    root_type_names = {
        item["name"]
        for item in internal_profile["public_root_exports"]
        if item.get("kind") in {"struct", "enum", "trait"}
    }
    for entry in internal_profile["declared_api_entries"]:
        root_type_names.update(entry["declaration_surface"].get("root_aliases", []))

    direct_api_roots = []
    public_trait_roots = []
    for rec in records:
        mid = rec.get("mir_identity")
        if not mid or mid not in mir_functions:
            continue
        if rec["id"] in api_entry_ids:
            direct_api_roots.append(mid)
            continue
        impl_trait = rec.get("impl_trait")
        if impl_trait:
            trait_short = impl_trait.split("<")[0].split("::")[-1]
            parts = rec["id"].split("::")
            owner_short = parts[-2] if len(parts) >= 2 else ""
            if trait_short in PUBLIC_TRAIT_ROOTS and owner_short in root_type_names:
                public_trait_roots.append(mid)

    direct_witnesses = bfs_witnesses(direct_api_roots, graph)
    trait_witnesses = bfs_witnesses(public_trait_roots, graph)
    ctfe_witnesses = bfs_witnesses(const_targets, graph)

    accounting = {row["id"]: row["status"] for row in coverage["functions"]} if coverage else {}

    classified = []
    for rec in records:
        mid = rec.get("mir_identity")
        origin = rec["origin"]
        if rec["id"] in api_entry_ids and not mid:
            stage = "abstract_public_trait_callback"
            witness = [rec["id"]]
        elif mid in direct_witnesses:
            stage = "public_api_direct_entry" if rec["id"] in api_entry_ids else "reachable_from_public_api"
            witness = direct_witnesses[mid]
        elif mid in trait_witnesses:
            stage = "public_trait_entry" if mid in public_trait_roots else "reachable_from_public_trait"
            witness = trait_witnesses[mid]
        elif mid in ctfe_witnesses:
            stage = "ctfe_const_initializer_reachable"
            witness = ctfe_witnesses[mid]
        elif origin == "adt_constructor":
            stage = "adt_constructor_item"
            witness = []
        else:
            stage = "not_reached_in_production_mir"
            witness = []

        classified.append({
            "id": rec["id"],
            "origin": origin,
            "impl_trait": rec.get("impl_trait"),
            "mir_identity": mid,
            "stage": stage,
            "witness_depth": len(witness),
            "witness_entry": witness[0] if witness else None,
            "accounting_status": accounting.get(rec["id"]) if origin == "explicit_source_declaration" else None,
        })

    explicit = [row for row in classified if row["origin"] == "explicit_source_declaration"]
    all_stage_counts = dict(sorted(Counter(row["stage"] for row in classified).items()))
    explicit_stage_counts = dict(sorted(Counter(row["stage"] for row in explicit).items()))
    explicit_by_accounting = dict(sorted(Counter(
        f"{row['stage']}::{row['accounting_status']}" for row in explicit
    ).items()))
    return {
        "schema_version": 1,
        "status": "mir_public_entry_reachability_computed",
        "ready_for_external_validation": False,
        "public_entry_reachability_qualified": True,
        "counts": {
            "mir_function_bodies": len(mir_functions),
            "mir_const_bodies": len(mir_constants),
            "direct_public_api_entries": len(api_entry_ids),
            "direct_public_api_mir_roots": len(set(direct_api_roots)),
            "public_trait_mir_roots": len(set(public_trait_roots)),
            "ctfe_mir_roots": len(const_targets),
            "total_records": len(classified),
            "explicit_source_declarations": len(explicit),
            "all_records_by_stage": all_stage_counts,
            "explicit_declarations_by_stage": explicit_stage_counts,
            "explicit_declarations_by_stage_and_accounting": explicit_by_accounting,
        },
        "records": classified,
        "claim_boundary": (
            "Transitive call-graph reachability extracted from rustc --emit=mir over the isolated "
            "native production library, seeded from all 70 declared public API entries, public trait "
            "implementations on root-exported types, and production const/static CTFE bodies. "
            "Includes FromResidual -> From error-conversion edges, lexical closure ownership, and "
            "PageSink trait dispatch. External caller callbacks (std::io::Read, custom PageSink "
            "implementors) remain explicit reviewed boundaries. This is structural MIR reachability, "
            "not dynamic execution coverage, admissible input-domain proof, or normative approval."
        ),
    }


def tool_bindings(root):
    return {name: digest(root / name) for name in TOOLS}


def collect(root, compiler_dir, profile_path, output_dir, coverage_path=None):
    compiler = validate_compiler(root, compiler_dir)
    profile = validate_snapshot(root, compiler_dir, profile_path)
    coverage = load_json(coverage_path) if coverage_path is not None else None
    mir_path = compiler_dir / "compiler-mir.txt"
    result = compute_reachability(compiler, profile, mir_path.read_text(), coverage)
    result["source_bindings"] = tool_bindings(root)
    result["inputs"] = {
        "compiler_report_sha256": digest(compiler_dir / "report.json"),
        "compiler_mir_sha256": digest(mir_path),
        "internal_profile_sha256": digest(profile_path),
        "production_proof_coverage_sha256": digest(coverage_path) if coverage_path else None,
    }
    output_dir.mkdir(parents=True, exist_ok=True)
    (output_dir / "report.json").write_text(json.dumps(result, indent=2) + "\n")
    return result


def validate_existing(root, compiler_dir, profile_path, output_dir, coverage_path=None):
    report = load_json(output_dir / "report.json")
    compiler = validate_compiler(root, compiler_dir)
    profile = validate_snapshot(root, compiler_dir, profile_path)
    coverage = load_json(coverage_path) if coverage_path is not None else None
    mir_path = compiler_dir / "compiler-mir.txt"
    expected = compute_reachability(compiler, profile, mir_path.read_text(), coverage)
    expected["source_bindings"] = tool_bindings(root)
    expected["inputs"] = {
        "compiler_report_sha256": digest(compiler_dir / "report.json"),
        "compiler_mir_sha256": digest(mir_path),
        "internal_profile_sha256": digest(profile_path),
        "production_proof_coverage_sha256": digest(coverage_path) if coverage_path else None,
    }
    if report != expected:
        raise ValueError("stale or altered MIR reachability report")
    return report


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--compiler-inventory", type=Path, required=True)
    parser.add_argument("--internal-profile", type=Path, required=True)
    parser.add_argument("--coverage-json", type=Path)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--check-existing", action="store_true")
    arguments = parser.parse_args()
    try:
        if arguments.check_existing:
            report = validate_existing(
                ROOT, arguments.compiler_inventory, arguments.internal_profile,
                arguments.output_dir, arguments.coverage_json,
            )
        else:
            report = collect(
                ROOT, arguments.compiler_inventory, arguments.internal_profile,
                arguments.output_dir, arguments.coverage_json,
            )
    except (OSError, ValueError, KeyError, TypeError) as error:
        print(f"reachability collection failed: {error}", file=sys.stderr)
        return 1
    print(json.dumps({
        "status": report["status"],
        "public_entry_reachability_qualified": report["public_entry_reachability_qualified"],
        "ready_for_external_validation": report["ready_for_external_validation"],
        "counts": report["counts"],
    }, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
