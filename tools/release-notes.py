#!/usr/bin/env python3
"""Print the notes of the current development release as Markdown.

Takes the entry of the workspace version from `releases` in docs/changes.json, or `unreleased` when the version
has no entry yet.
"""
import json
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
history = json.loads((ROOT / "docs/changes.json").read_text())
entry = next((r for r in history["releases"] if r.get("version") == version), None)
sections = entry["changes"] if entry else history["unreleased"]

print(f"Development pre-release `{version}`. Any development release can change the API; require it exactly:")
print(f'\n```toml\nxen = {{ package = "xen-ui", version = "={version}" }}\n```\n')
for title, items in sections.items():
    if items:
        print(f"## {title}\n")
        for item in items:
            print(f"- {item}")
        print()
