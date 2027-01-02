#!/usr/bin/env python3
# ARCHIVED — the Rust implementation's release tooling.
#
# Part of the retired Rust tree (LEGACY-RUST.md). Nothing in CI runs this any more, and the NEXUS
# assets it validates and signs are no longer published: both beta releases were withdrawn
# (docs/legacy-rust/release-inventory.md). Kept as the record of how those packages were built and
# verified. The BloodFlow release pipeline is planned in blood/docs/bloodflow-release-plan.md.
"""Structural package checks; this is not a desktop installation test."""

from __future__ import annotations

import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import tarfile
import tomllib
import zipfile

REQUIRED = {
    "windows-x64-setup": "NEXUS-*-windows-x64-setup.exe",
    "windows-x64-portable": "NEXUS-*-windows-x64-portable.zip",
    "macos-arm64-dmg": "NEXUS-*-macos-arm64.dmg",
    "macos-arm64-zip": "NEXUS-*-macos-arm64.zip",
    "macos-x64-dmg": "NEXUS-*-macos-x64.dmg",
    "macos-x64-zip": "NEXUS-*-macos-x64.zip",
    "linux-x64-appimage": "NEXUS-*-linux-x64.AppImage",
    "linux-x64-deb": "NEXUS-*-linux-x64.deb",
    "linux-x64-rpm": "NEXUS-*-linux-x64.rpm",
    "linux-x64-tar": "NEXUS-*-linux-x64.tar.gz",
}


def one(dist: Path, pattern: str) -> Path:
    matches = sorted(dist.glob(pattern))
    if len(matches) != 1:
        raise ValueError(f"expected exactly one {pattern}, found {len(matches)}")
    path = matches[0]
    if path.stat().st_size == 0:
        raise ValueError(f"empty package: {path}")
    return path


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def check_archives(dist: Path) -> None:
    windows = one(dist, REQUIRED["windows-x64-portable"])
    with zipfile.ZipFile(windows) as archive:
        names = set(archive.namelist())
        if not any(name.endswith("NEXUS.exe") for name in names):
            raise ValueError("Windows portable ZIP has no NEXUS.exe")
    for pattern in (REQUIRED["macos-arm64-zip"], REQUIRED["macos-x64-zip"]):
        with zipfile.ZipFile(one(dist, pattern)) as archive:
            names = set(archive.namelist())
            if not any(name.endswith("Contents/MacOS/BloodFlow") for name in names):
                raise ValueError(f"macOS ZIP has no app executable: {pattern}")
    with tarfile.open(one(dist, REQUIRED["linux-x64-tar"]), "r:gz") as archive:
        if not any(name.endswith("usr/bin/nexus") for name in archive.getnames()):
            raise ValueError("Linux TAR.GZ has no usr/bin/nexus")


def check_linux_packages(dist: Path) -> None:
    deb = one(dist, REQUIRED["linux-x64-deb"])
    subprocess.run(["dpkg-deb", "--info", str(deb)], check=True, capture_output=True)
    subprocess.run(["dpkg-deb", "--contents", str(deb)], check=True, capture_output=True)
    rpm = one(dist, REQUIRED["linux-x64-rpm"])
    subprocess.run(["rpm", "-qip", str(rpm)], check=True, capture_output=True)
    subprocess.run(["rpm", "-qpl", str(rpm)], check=True, capture_output=True)
    appimage = one(dist, REQUIRED["linux-x64-appimage"])
    if not os.access(appimage, os.X_OK):
        raise ValueError("AppImage is not executable")
    with appimage.open("rb") as source:
        if source.read(4) != b"\x7fELF":
            raise ValueError("AppImage is not an ELF executable")


def write_checksums(dist: Path) -> None:
    files = sorted(
        path
        for path in dist.iterdir()
        if path.is_file()
        and (path.name.startswith("NEXUS-") or path.name == "update.json")
        and path.name != "SHA256SUMS.txt"
    )
    lines = [f"{sha256(path)}  {path.name}" for path in files]
    (dist / "SHA256SUMS.txt").write_text("\n".join(lines) + "\n")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, required=True)
    parser.add_argument("--workspace-manifest", type=Path)
    parser.add_argument("--expected-version")
    parser.add_argument("--checksums", action="store_true")
    args = parser.parse_args()
    try:
        if args.expected_version:
            if not args.expected_version.startswith("v"):
                raise ValueError("expected release version must be a v-prefixed tag")
            expected = args.expected_version.removeprefix("v")
            if args.workspace_manifest:
                with args.workspace_manifest.open("rb") as source:
                    workspace = tomllib.load(source)
                actual = workspace["workspace"]["package"]["version"]
                if actual != expected:
                    raise ValueError(f"workspace version {actual} does not match {expected}")
            for pattern in REQUIRED.values():
                path = one(args.dist, pattern)
                if not path.name.startswith(f"NEXUS-{args.expected_version}-"):
                    raise ValueError(
                        f"package {path.name} does not belong to {args.expected_version}"
                    )
        for pattern in REQUIRED.values():
            one(args.dist, pattern)
        check_archives(args.dist)
        check_linux_packages(args.dist)
        if args.checksums:
            write_checksums(args.dist)
        print("structural package checks passed; manual installation tests are still required")
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError, zipfile.BadZipFile, tarfile.TarError) as error:
        print(f"package validation error: {error}")
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
