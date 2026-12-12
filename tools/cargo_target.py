#!/usr/bin/env python3
"""Print the Cargo target directory for a member manifest."""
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
    if sys.argv[1] == "--cleat-bin":
        root = Path(__file__).resolve().parents[1]
        cleat = Path(os.environ.get("WHEELHOUSE_CLEAT_DIR") or root.parent / "cleat")
        override = os.environ.get("WHEELHOUSE_CLEAT_TARGET_DIR") or os.environ.get("CARGO_TARGET_DIR")
        target = (root / override).resolve() if override else target_directory(cleat / "crates/cleat/Cargo.toml", cwd=cleat)
        print(target / "debug" / "cleat")
    else:
        print(target_directory(sys.argv[1], cwd=Path.cwd()))
