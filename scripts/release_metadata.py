#!/usr/bin/env python3
# ARCHIVED — the Rust implementation's release tooling.
#
# Part of the retired Rust tree (LEGACY-RUST.md). Nothing in CI runs this any more, and the NEXUS
# assets it validates and signs are no longer published: both beta releases were withdrawn
# (docs/legacy-rust/release-inventory.md). Kept as the record of how those packages were built and
# verified. The BloodFlow release pipeline is planned in blood/docs/bloodflow-release-plan.md.
"""Create or verify BloodFlow signed update metadata using only Python + OpenSSL.

The private key is read from a file and is never printed or embedded in the
metadata. The signature covers canonical JSON payload bytes, matching
nexus-maintenance's Ed25519 verifier.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
from urllib.parse import quote, urlparse

PLATFORMS = ("windows-x64", "macos-arm64", "macos-x64", "linux-x64")
VERSION_RE = re.compile(
    r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)"
    r"(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?"
    r"(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$"
)
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")


def normalize_version(raw: str) -> str:
    version = raw.removeprefix("v")
    if not VERSION_RE.fullmatch(version):
        raise ValueError(f"invalid semantic release version: {raw!r}")
    return version


def release_tag(raw: str) -> str:
    version = normalize_version(raw)
    return raw if raw.startswith("v") else f"v{version}"


def validate_key_id(key_id: str) -> None:
    if (
        not isinstance(key_id, str)
        or not key_id.strip()
        or len(key_id.encode("utf-8")) > 128
    ):
        raise ValueError("invalid update key identifier")


def validate_payload(payload: dict, expected_version: str | None = None) -> None:
    if not isinstance(payload, dict) or set(payload) != {
        "schema_version",
        "channel",
        "version",
        "minimum_version",
        "assets",
        "notes",
    }:
        raise ValueError("invalid update payload fields")
    if (
        isinstance(payload["schema_version"], bool)
        or not isinstance(payload["schema_version"], int)
        or payload["schema_version"] != 1
        or payload["channel"] not in ("stable", "beta")
    ):
        raise ValueError("unsupported update schema or channel")
    version = normalize_version(str(payload["version"]))
    if payload["version"] != version or (expected_version and version != expected_version):
        raise ValueError("update payload version does not match the requested release")
    minimum = payload["minimum_version"]
    if minimum is not None:
        if not isinstance(minimum, str) or normalize_version(minimum) != minimum:
            raise ValueError("invalid signed minimum version")
    notes = payload["notes"]
    if (
        not isinstance(notes, list)
        or len(notes) > 20
        or any(
            not isinstance(note, str)
            or len(note.encode("utf-8")) > 512
            or "\0" in note
            for note in notes
        )
    ):
        raise ValueError("invalid update notes")
    assets = payload["assets"]
    if not isinstance(assets, list) or not 1 <= len(assets) <= 32:
        raise ValueError("update must contain a bounded asset list")
    seen = set()
    for asset in assets:
        if not isinstance(asset, dict) or set(asset) != {
            "name",
            "platform",
            "url",
            "sha256",
            "size_bytes",
        }:
            raise ValueError("invalid update asset fields")
        name = asset["name"]
        platform = asset["platform"]
        if (
            not isinstance(name, str)
            or not name
            or name in (".", "..")
            or Path(name).name != name
            or "/" in name
            or "\\" in name
            or "\0" in name
            or len(name.encode("utf-8")) > 255
        ):
            raise ValueError("invalid update asset name")
        if platform not in PLATFORMS or platform_for(name) != platform:
            raise ValueError(f"asset platform does not match its filename: {name}")
        if not isinstance(asset["sha256"], str) or not SHA256_RE.fullmatch(asset["sha256"]):
            raise ValueError("invalid update asset SHA-256")
        size = asset["size_bytes"]
        if isinstance(size, bool) or not isinstance(size, int) or not 1 <= size <= 2 * 1024**3:
            raise ValueError("invalid update asset size")
        if not isinstance(asset["url"], str):
            raise ValueError("update asset URL must be a string")
        parsed = urlparse(asset["url"])
        if (
            parsed.scheme != "https"
            or not parsed.hostname
            or parsed.username is not None
            or parsed.password is not None
            or len(asset["url"]) > 8_192
        ):
            raise ValueError("update assets require bounded credential-free HTTPS URLs")
        key = (platform, name)
        if key in seen:
            raise ValueError(f"duplicate update asset: {key}")
        seen.add(key)


def reject_json_constant(value: str) -> None:
    raise ValueError(f"invalid JSON number: {value}")


def canonical(payload: dict) -> bytes:
    return json.dumps(
        payload, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    ).encode("utf-8")


def run_openssl(arguments: list[str]) -> bytes:
    command = ["openssl", *arguments]
    result = subprocess.run(command, capture_output=True, check=False)
    if result.returncode:
        raise RuntimeError(result.stderr.decode("utf-8", "replace").strip())
    return result.stdout


def platform_for(filename: str) -> str:
    matches = [platform for platform in PLATFORMS if platform in filename]
    if len(matches) != 1:
        raise ValueError(f"cannot determine package platform from {filename!r}")
    return matches[0]


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def public_key_from_private(private_key: Path) -> tuple[bytes, bytes]:
    der = run_openssl(["pkey", "-in", str(private_key), "-pubout", "-outform", "DER"])
    # Ed25519 SubjectPublicKeyInfo is a 44-byte DER value with a 32-byte key.
    if len(der) != 44:
        raise ValueError("the update private key is not an Ed25519 key")
    pem = run_openssl(["pkey", "-in", str(private_key), "-pubout"])
    return der[-32:], pem


def sign_payload(payload: dict, private_key: Path) -> bytes:
    with tempfile.TemporaryDirectory(prefix="nexus-update-sign-") as temporary:
        directory = Path(temporary)
        payload_path = directory / "payload.json"
        signature_path = directory / "signature.bin"
        payload_path.write_bytes(canonical(payload))
        run_openssl(
            [
                "pkeyutl",
                "-sign",
                "-inkey",
                str(private_key),
                "-rawin",
                "-in",
                str(payload_path),
                "-out",
                str(signature_path),
            ]
        )
        return signature_path.read_bytes()


def verify_signature(payload: dict, signature: bytes, public_key: Path) -> None:
    with tempfile.TemporaryDirectory(prefix="nexus-update-verify-") as temporary:
        directory = Path(temporary)
        payload_path = directory / "payload.json"
        signature_path = directory / "signature.bin"
        payload_path.write_bytes(canonical(payload))
        signature_path.write_bytes(signature)
        run_openssl(
            [
                "pkeyutl",
                "-verify",
                "-pubin",
                "-inkey",
                str(public_key),
                "-rawin",
                "-in",
                str(payload_path),
                "-sigfile",
                str(signature_path),
            ]
        )


def create_metadata(args: argparse.Namespace) -> None:
    validate_key_id(args.key_id)
    assets_dir = args.assets_dir
    version = normalize_version(args.version)
    tag = release_tag(args.version)
    files = sorted(
        path
        for path in assets_dir.iterdir()
        if path.is_file()
        and path.name.startswith("NEXUS-")
        and not path.name.endswith((".txt", ".json"))
    )
    if not files:
        raise ValueError(f"no BloodFlow package files found in {assets_dir}")
    assets = []
    seen = set()
    for path in files:
        platform = platform_for(path.name)
        key = (platform, path.name)
        if key in seen:
            raise ValueError(f"duplicate package asset: {key}")
        seen.add(key)
        assets.append(
            {
                "name": path.name,
                "platform": platform,
                "url": f"{args.release_base_url.rstrip('/')}/download/{tag}/{quote(path.name)}",
                "sha256": sha256(path),
                "size_bytes": path.stat().st_size,
            }
        )
    assets.sort(key=lambda asset: (asset["platform"], asset["name"]))
    payload = {
        "schema_version": 1,
        "channel": args.channel,
        "version": version,
        "minimum_version": version,
        "assets": assets,
        "notes": [
            f"BloodFlow {version} {args.channel} release. Review and install packages manually."
        ],
    }
    validate_payload(payload, version)
    private_key = args.private_key
    os.chmod(private_key, 0o600)
    public_der, public_pem = public_key_from_private(private_key)
    if args.public_key_hex:
        if public_der.hex() != args.public_key_hex.lower():
            raise ValueError("configured NEXUS_UPDATE_PUBLIC_KEY does not match the signing key")
    if args.public_key_out:
        args.public_key_out.write_bytes(public_pem)
        os.chmod(args.public_key_out, 0o600)
    signature = sign_payload(payload, private_key)
    envelope = {
        "payload": payload,
        "signature": signature.hex(),
        "key_id": args.key_id,
    }
    args.output.write_text(json.dumps(envelope, indent=2, ensure_ascii=False) + "\n")
    verify_signature(payload, signature, args.public_key_out or args.public_key)
    print(f"signed {len(assets)} package asset(s) for {version}")


def verify_metadata(args: argparse.Namespace) -> None:
    validate_key_id(args.key_id)
    envelope = json.loads(
        args.output.read_text(), parse_constant=reject_json_constant
    )
    if not isinstance(envelope, dict) or set(envelope) != {"payload", "signature", "key_id"}:
        raise ValueError("invalid update envelope fields")
    if envelope["key_id"] != args.key_id:
        raise ValueError("update key identifier mismatch")
    payload = envelope["payload"]
    version = normalize_version(args.version)
    validate_payload(payload, version)
    if payload["channel"] != args.channel:
        raise ValueError("update channel does not match the requested release")
    signature = bytes.fromhex(envelope["signature"])
    if len(signature) != 64:
        raise ValueError("invalid Ed25519 signature length")
    verify_signature(payload, signature, args.public_key)
    tag = release_tag(args.version)
    for asset in payload["assets"]:
        expected_url = (
            f"{args.release_base_url.rstrip('/')}/download/{tag}/{quote(asset['name'])}"
        )
        if asset["url"] != expected_url:
            raise ValueError(f"asset URL does not match this release: {asset['name']}")
        path = args.assets_dir / asset["name"]
        if not path.is_file():
            raise ValueError(f"missing package asset: {path}")
        if path.stat().st_size != asset["size_bytes"] or sha256(path) != asset["sha256"]:
            raise ValueError(f"package integrity mismatch: {path}")
    print(f"verified signature and {len(payload['assets'])} package asset(s)")


def parser() -> argparse.ArgumentParser:
    result = argparse.ArgumentParser(description=__doc__)
    result.add_argument("--assets-dir", type=Path, required=True)
    result.add_argument("--output", type=Path, required=True)
    result.add_argument("--version", required=True)
    result.add_argument("--channel", choices=("stable", "beta"), default="beta")
    result.add_argument("--key-id", default="nexus-release-v1")
    result.add_argument("--release-base-url", required=True)
    result.add_argument("--private-key", type=Path)
    result.add_argument("--public-key", type=Path)
    result.add_argument("--public-key-hex")
    result.add_argument("--public-key-out", type=Path)
    result.add_argument("--verify-only", action="store_true")
    return result


def main() -> int:
    args = parser().parse_args()
    try:
        if args.verify_only:
            if not args.public_key:
                raise ValueError("--public-key is required with --verify-only")
            verify_metadata(args)
        else:
            if not args.private_key:
                raise ValueError("--private-key is required to sign metadata")
            if not args.public_key_out and not args.public_key:
                raise ValueError("provide --public-key-out or --public-key for verification")
            create_metadata(args)
    except (OSError, ValueError, TypeError, KeyError, RuntimeError, json.JSONDecodeError) as error:
        print(f"release metadata error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
