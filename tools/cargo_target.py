#!/usr/bin/env python3
"""Print a Cargo member's target directory or resolve the Cleat diagnostic binary."""
import json
import os
import subprocess
import sys
from pathlib import Path


def target_directory(manifest, *, cwd=None):
    manifest = Path(manifest).resolve()
    metadata = subprocess.check_output(
        ["cargo", "metadata", "--no-deps", "--format-version=1",
         "--manifest-path", str(manifest)],
        cwd=cwd or manifest.parent, text=True,
    )
    return Path(json.loads(metadata)["target_directory"])


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: cargo_target.py MANIFEST | --cleat-bin")
    if sys.argv[1] == "--cleat-bin":
        root = Path(__file__).resolve().parents[1]
        cleat = (root / (os.environ.get("WHEELHOUSE_CLEAT_DIR") or "../cleat")).resolve()
        # The native build interprets relative output overrides from the Wheelhouse root.
        override = os.environ.get("WHEELHOUSE_CLEAT_TARGET_DIR") or os.environ.get("CARGO_TARGET_DIR")
        target = (root / override).resolve() if override else target_directory(cleat / "crates/cleat/Cargo.toml", cwd=cleat)
        # Match native/build.sh, which selects release when the variable is present.
        profile = "release" if "release" in os.environ else "debug"
        print(target / profile / "cleat")
    else:
        # Keep Cargo configuration and relative paths scoped to the caller.
        print(target_directory(sys.argv[1], cwd=Path.cwd()))
