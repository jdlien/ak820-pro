#!/usr/bin/env python3
"""Restore the pinned Studio firmware source without modifying other clones."""
import hashlib
import json
from pathlib import Path
import subprocess

root = Path(__file__).resolve().parents[1]
manifest = json.loads((root / "firmware/studio-source.json").read_text())
bundle = root / "firmware" / manifest["bundle"]
if hashlib.sha256(bundle.read_bytes()).hexdigest() != manifest["bundle_sha256"]:
    raise SystemExit("Studio source bundle checksum mismatch.")
target = root / ".studio-qmk"
if target.exists():
    raise SystemExit(f"{target} already exists; it was left unchanged.")
def git(*args):
    subprocess.run(["git", *map(str, args)], check=True)
git("clone", "--no-checkout", manifest["upstream_url"], target)
git("-C", target, "cat-file", "-e", manifest["base_commit"] + "^{commit}")
git("-C", target, "bundle", "verify", bundle)
git("-C", target, "fetch", bundle, "refs/heads/codex/studio-lighting")
git("-C", target, "checkout", "--detach", manifest["studio_commit"])
git("-C", target, "submodule", "update", "--init", "--recursive")
print(f"Pinned Studio firmware is at {target}")
print(f"After installing the build toolchain: AK820_QMK_HOME='{target}' ./build.sh fpb")
print("Use daily instead of fpb only for the standard LCD panel.")
