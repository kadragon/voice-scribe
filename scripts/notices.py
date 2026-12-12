"""Collect attribution from the locked dependency graph for the target Mac."""
import json
from pathlib import Path
import subprocess

packages = json.loads(subprocess.check_output([
    "cargo", "metadata", "--locked", "--format-version=1",
    "--filter-platform=aarch64-apple-darwin",
]))["packages"]
with Path(".build/ThirdParty.txt").open("w") as out:
    for item in sorted(packages, key=lambda x: x["name"]):
        if not item["source"]:
            continue
        print(item["name"], item["version"], item["license"], item["repository"] or "", file=out)
        root = Path(item["manifest_path"]).parent
        for path in sorted(root.iterdir()):
            if path.is_file() and path.name.upper().startswith(("LICENSE", "NOTICE", "COPYING", "THIRD-PARTY-LICENSE")):
                print(path.read_text(errors="replace"), file=out)
        print(file=out)
