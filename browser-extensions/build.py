#!/usr/bin/env python3
"""Build and statically validate the BloodFlow browser extensions."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import shutil

ROOT = Path(__file__).resolve().parent
SOURCE = ROOT / "src"


def read(name: str) -> str:
    return (SOURCE / name).read_text(encoding="utf-8")


def validate(source: str, name: str) -> None:
    forbidden = (
        "console.log",
        "console.error",
        "onBeforeSendHeaders",
        "onHeadersReceived",
    )
    for marker in forbidden:
        if marker in source:
            raise ValueError(f"{name} contains forbidden marker: {marker}")


def build(output: Path) -> None:
    chrome_manifest = json.loads(read("manifest.chrome.json"))
    firefox_manifest = json.loads(read("manifest.firefox.json"))
    assert chrome_manifest["manifest_version"] == 3
    assert firefox_manifest["manifest_version"] == 2
    assert "webRequest" in chrome_manifest["permissions"]
    assert "webRequest" in firefox_manifest["permissions"]
    assert "contextMenus" in chrome_manifest["permissions"]
    assert "contextMenus" in firefox_manifest["permissions"]

    common = read("common.js")
    background = read("background.js")
    popup = read("popup.js")
    for name, source in (
        ("common.js", common),
        ("background.js", background),
        ("popup.js", popup),
    ):
        validate(source, name)

    if output.exists():
        shutil.rmtree(output)
    for target, manifest in (("chrome", chrome_manifest), ("edge", chrome_manifest), ("firefox", firefox_manifest)):
        destination = output / target
        destination.mkdir(parents=True)
        (destination / "manifest.json").write_text(
            json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
        )
        (destination / "common.js").write_text(common, encoding="utf-8")
        (destination / "popup.js").write_text(popup, encoding="utf-8")
        (destination / "popup.html").write_text(read("popup.html"), encoding="utf-8")
        if target == "firefox":
            (destination / "background.js").write_text(background, encoding="utf-8")
        else:
            # MV3 service workers load one entry point. Firefox uses the
            # manifest's ordered scripts instead.
            (destination / "background.js").write_text(
                common + "\n" + background, encoding="utf-8"
            )
    print(f"Built and validated BloodFlow extensions in {output}")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--output", type=Path, default=ROOT / "dist")
    args = parser.parse_args()
    build(args.output.resolve())


if __name__ == "__main__":
    main()
