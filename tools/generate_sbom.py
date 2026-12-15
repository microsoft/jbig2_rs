#!/usr/bin/env python3
"""Generate a deterministic CycloneDX 1.5 SBOM for a verified dependency-free crate archive."""

import argparse
import hashlib
import json
import re
import sys
import tomllib
import uuid
from pathlib import Path


REPOSITORY = "microsoft/jbig2_rs"
REPOSITORY_URL = f"https://github.com/{REPOSITORY}"
SHA1_OR_COMMIT = re.compile(r"[0-9a-f]{40}")
SHA256 = re.compile(r"[0-9a-f]{64}")


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(65536), b""):
            digest.update(chunk)
    return digest.hexdigest()


def build_sbom(
    manifest: dict,
    archive_path: Path,
    *,
    tag: str,
    commit: str,
    expected_sha256: str | None = None,
) -> dict:
    package = manifest.get("package")
    if not isinstance(package, dict):
        raise ValueError("Cargo.toml missing [package] table")
    name = package.get("name")
    version = package.get("version")
    license_id = package.get("license")
    description = package.get("description")
    if not all(isinstance(v, str) and v.strip() for v in (name, version, license_id)):
        raise ValueError("Cargo.toml must declare string name, version and license")
    if tag != f"v{version}":
        raise ValueError(f"release tag {tag!r} does not match manifest version {version!r}")
    if not SHA1_OR_COMMIT.fullmatch(commit):
        raise ValueError(f"invalid commit SHA: {commit!r}")
    runtime_dependencies = manifest.get("dependencies", {})
    if runtime_dependencies:
        raise ValueError("SBOM generator expects a zero-dependency runtime crate; update generator for runtime deps")
    archive_sha256 = sha256_file(archive_path)
    if expected_sha256 is not None:
        if not SHA256.fullmatch(expected_sha256):
            raise ValueError(f"invalid expected SHA-256: {expected_sha256!r}")
        if archive_sha256 != expected_sha256:
            raise ValueError(
                f"archive SHA-256 mismatch: computed {archive_sha256}, expected {expected_sha256}"
            )
    purl = f"pkg:cargo/{name}@{version}"
    serial = uuid.uuid5(
        uuid.NAMESPACE_URL,
        f"{REPOSITORY_URL}/releases/tag/{tag}#{archive_sha256}",
    )
    component = {
        "type": "library",
        "bom-ref": purl,
        "name": name,
        "version": version,
        "purl": purl,
        "licenses": [{"license": {"id": license_id}}],
        "hashes": [{"alg": "SHA-256", "content": archive_sha256}],
        "externalReferences": [
            {"type": "vcs", "url": f"{REPOSITORY_URL}/tree/{commit}"},
            {"type": "distribution", "url": f"https://crates.io/crates/{name}/{version}"},
        ],
    }
    if isinstance(description, str) and description.strip():
        component["description"] = description.strip()
    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": f"urn:uuid:{serial}",
        "version": 1,
        "metadata": {
            "component": component,
            "properties": [
                {"name": "release:tag", "value": tag},
                {"name": "release:commit", "value": commit},
                {"name": "release:archive", "value": archive_path.name},
            ],
        },
        "components": [],
        "dependencies": [{"ref": purl, "dependsOn": []}],
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Generate a deterministic CycloneDX 1.5 SBOM.")
    parser.add_argument("--manifest", type=Path, required=True)
    parser.add_argument("--archive", type=Path, required=True)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--expected-sha256")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    try:
        manifest = tomllib.loads(args.manifest.read_text(encoding="utf-8"))
        sbom = build_sbom(
            manifest,
            args.archive,
            tag=args.tag,
            commit=args.commit,
            expected_sha256=args.expected_sha256,
        )
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(json.dumps(sbom, indent=2) + "\n", encoding="utf-8")
        return 0
    except (OSError, ValueError, tomllib.TOMLDecodeError) as error:
        print(f"SBOM generation failed: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
