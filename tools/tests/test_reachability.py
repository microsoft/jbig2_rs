"""Unit tests for MIR-derived public-entry reachability collection."""

import copy
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import collect_reachability as cr


SAMPLE_MIR = """
const sample::TABLE: u32 = {
    let mut _0: u32;
    bb0: {
        _0 = sample::const_helper() -> [return: bb1, unwind continue];
                                         // mir::ConstOperand
                                         // + const_: Const { ty: fn() -> u32 {sample::const_helper}, val: Value(sample::const_helper) }
    }
}

fn sample::public_entry(_1: u32) -> std::result::Result<u32, sample::OuterErr> {
    bb0: {
        _2 = sample::<impl sample::Engine<'_>>::step(copy _1) -> [return: bb1, unwind continue];
                                         // + const_: Const { ty: fn(u32) -> u32 {sample::<impl sample::Engine<'_>>::step}, val: Value(sample::<impl sample::Engine<'_>>::step) }
        _0 = <std::result::Result<u32, sample::OuterErr> as std::ops::FromResidual<std::result::Result<!, sample::InnerErr>>>::from_residual(move _3) -> [return: bb2, unwind continue];
                                         // + const_: Const { ty: fn(), val: Value(<std::result::Result<u32, sample::OuterErr> as std::ops::FromResidual<std::result::Result<!, sample::InnerErr>>>::from_residual) }
    }
}

fn sample::public_entry::{closure#0}(_1: u32) -> u32 {
    bb0: {
        _0 = sample::closure_callee(copy _1) -> [return: bb1, unwind continue];
                                         // + const_: Const { ty: fn(u32) -> u32 {sample::closure_callee}, val: Value(sample::closure_callee) }
    }
}

fn sample::<impl at src/sample.rs:10:1: 10:15>::step(_1: u32) -> u32 {
    bb0: {
        return;
    }
}

fn sample::<impl at src/sample.rs:20:1: 20:40>::from(_1: sample::InnerErr) -> sample::OuterErr {
    bb0: {
        return;
    }
}

fn sample::closure_callee(_1: u32) -> u32 {
    bb0: {
        return;
    }
}

fn sample::<impl at src/sample.rs:30:1: 30:30>::default() -> sample::OuterErr {
    bb0: {
        _0 = sample::default_helper() -> [return: bb1, unwind continue];
                                         // + const_: Const { ty: fn() -> sample::OuterErr {sample::default_helper}, val: Value(sample::default_helper) }
    }
}

fn sample::default_helper() -> sample::OuterErr {
    bb0: {
        return;
    }
}

fn sample::const_helper() -> u32 {
    bb0: {
        return;
    }
}

fn sample::dead_internal() -> u32 {
    bb0: {
        return;
    }
}
"""


def sample_compiler_report():
    return {
        "records": [
            {
                "id": "sample::public_entry",
                "name": "public_entry",
                "origin": "explicit_source_declaration",
                "impl_trait": None,
                "mir_identity": "sample::public_entry",
            },
            {
                "id": "sample::public_entry::{closure#0}",
                "origin": "closure",
                "impl_trait": None,
                "mir_identity": "sample::public_entry::{closure#0}",
            },
            {
                "id": "sample::Engine::step",
                "name": "step",
                "origin": "explicit_source_declaration",
                "impl_trait": None,
                "mir_identity": "sample::<impl at src/sample.rs:10:1: 10:15>::step",
            },
            {
                "id": "sample::OuterErr::from",
                "name": "from",
                "origin": "explicit_source_declaration",
                "impl_trait": "From<InnerErr>",
                "mir_identity": "sample::<impl at src/sample.rs:20:1: 20:40>::from",
            },
            {
                "id": "sample::closure_callee",
                "name": "closure_callee",
                "origin": "explicit_source_declaration",
                "impl_trait": None,
                "mir_identity": "sample::closure_callee",
            },
            {
                "id": "sample::OuterErr::default",
                "name": "default",
                "origin": "explicit_source_declaration",
                "impl_trait": "Default",
                "mir_identity": "sample::<impl at src/sample.rs:30:1: 30:30>::default",
            },
            {
                "id": "sample::default_helper",
                "name": "default_helper",
                "origin": "explicit_source_declaration",
                "impl_trait": None,
                "mir_identity": "sample::default_helper",
            },
            {
                "id": "sample::const_helper",
                "name": "const_helper",
                "origin": "explicit_source_declaration",
                "impl_trait": None,
                "mir_identity": "sample::const_helper",
            },
            {
                "id": "sample::dead_internal",
                "name": "dead_internal",
                "origin": "explicit_source_declaration",
                "impl_trait": None,
                "mir_identity": "sample::dead_internal",
            },
            {
                "id": "sample::Sink::emit",
                "name": "emit",
                "origin": "explicit_source_declaration",
                "impl_trait": None,
                "mir_identity": None,
            },
        ]
    }


def sample_internal_profile():
    return {
        "public_root_exports": [
            {"name": "OuterErr", "kind": "struct"},
            {"name": "Sink", "kind": "trait"},
        ],
        "declared_api_entries": [
            {
                "id": "sample::public_entry",
                "declaration_surface": {"category": "root_reexported_function", "root_aliases": ["public_entry"]},
            },
            {
                "id": "sample::Sink::emit",
                "declaration_surface": {"category": "root_trait_method", "root_aliases": ["Sink"]},
            },
        ],
    }


class ReachabilityTests(unittest.TestCase):
    def test_split_top_level_segments_preserves_nested_generics(self):
        path = "arithmetic::decoding::<impl arithmetic::ArithmeticDecoder<'_>>::decode_signal"
        self.assertEqual(
            cr.split_top_level_segments(path),
            ["arithmetic", "decoding", "<impl arithmetic::ArithmeticDecoder<'_>>", "decode_signal"],
        )

    def test_extract_from_residual_pair_maps_error_conversion(self):
        callee = (
            "<std::result::Result<u32, error::DecodeError> as "
            "std::ops::FromResidual<std::result::Result<!, error::MalformedError>>>::from_residual"
        )
        self.assertEqual(cr.extract_from_residual_pair(callee), ("DecodeError", "MalformedError"))
        same = (
            "<std::result::Result<u32, error::DecodeError> as "
            "std::ops::FromResidual<std::result::Result<!, error::DecodeError>>>::from_residual"
        )
        self.assertIsNone(cr.extract_from_residual_pair(same))

    def test_compute_reachability_classifies_all_stages_deterministically(self):
        coverage = {
            "functions": [
                {"id": rec["id"], "status": "verified" if rec["id"] != "sample::Sink::emit" else "reviewed-verifier-limitation"}
                for rec in sample_compiler_report()["records"]
                if rec["origin"] == "explicit_source_declaration"
            ]
        }
        result = cr.compute_reachability(
            sample_compiler_report(), sample_internal_profile(), SAMPLE_MIR, coverage,
        )
        self.assertEqual(result["status"], "mir_public_entry_reachability_computed")
        self.assertTrue(result["public_entry_reachability_qualified"])
        self.assertFalse(result["ready_for_external_validation"])

        stages = {row["id"]: row["stage"] for row in result["records"]}
        self.assertEqual(stages["sample::public_entry"], "public_api_direct_entry")
        self.assertEqual(stages["sample::Sink::emit"], "abstract_public_trait_callback")
        self.assertEqual(stages["sample::Engine::step"], "reachable_from_public_api")
        self.assertEqual(stages["sample::OuterErr::from"], "reachable_from_public_api")
        self.assertEqual(stages["sample::public_entry::{closure#0}"], "reachable_from_public_api")
        self.assertEqual(stages["sample::closure_callee"], "reachable_from_public_api")
        self.assertEqual(stages["sample::OuterErr::default"], "public_trait_entry")
        self.assertEqual(stages["sample::default_helper"], "reachable_from_public_trait")
        self.assertEqual(stages["sample::const_helper"], "ctfe_const_initializer_reachable")
        self.assertEqual(stages["sample::dead_internal"], "not_reached_in_production_mir")

        # Determinism check across repeated invocations
        second = cr.compute_reachability(
            sample_compiler_report(), sample_internal_profile(), SAMPLE_MIR, coverage,
        )
        self.assertEqual(result, second)


if __name__ == "__main__":
    unittest.main()
