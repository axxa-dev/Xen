#!/usr/bin/env python3
"""Render docs/changes.json as Markdown.

    python3 tools/release-notes.py              # the notes of the current development release
    python3 tools/release-notes.py --changelog  # the whole history, the content of .github/CHANGELOG.md

The notes take the entry of the workspace version from `releases`, or `unreleased` when the version has no entry yet.
`.github/CHANGELOG.md` is generated: change docs/changes.json, then run
`python3 tools/release-notes.py --changelog > .github/CHANGELOG.md`. The gate compares the two.
Its links are relative to `.github/`, where the file lives; the name in the root is a link to it.
"""
import json
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def sections(changes, heading):
    lines = []
    for title, items in changes.items():
        if items:
            lines += [f"{heading} {title}", ""] + [f"- {item}" for item in items] + [""]
    return lines


def notes(history, version):
    entry = next((r for r in history["releases"] if r.get("version") == version), None)
    return [
        f"Development pre-release `{version}`. Any development release can change the API; require it exactly:",
        "",
        "```toml",
        f'xen = {{ package = "xen-ui", version = "={version}" }}',
        "```",
        "",
    ] + sections(entry["changes"] if entry else history["unreleased"], "##")


def changelog(history):
    lines = [
        "# Change log",
        "",
        "Generated from [`docs/changes.json`](../docs/changes.json) by `python3 tools/release-notes.py --changelog`. "
        "Change that file, not this one.",
        "",
        "Every release is a development pre-release, `0.1.0-dev.N`, and any of them can change the API "
        "([D-0040](../docs/decisions/0040-registry-development-versions.md)). "
        "Changes that need something from a consumer have a note in [`docs/user/migrations/`](../docs/user/migrations/).",
        "",
    ]
    unreleased = sections(history["unreleased"], "###")
    if unreleased:
        lines += ["## Unreleased", ""] + unreleased
    for release in history["releases"]:
        lines += [f"## {release['version']} ({release['date']})", ""] + sections(release["changes"], "###")
    return lines[:-1]


def main():
    history = json.loads((ROOT / "docs/changes.json").read_text())
    if sys.argv[1:] == ["--changelog"]:
        lines = changelog(history)
    elif len(sys.argv) == 1:
        version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
        lines = notes(history, version)
    else:
        print(__doc__, file=sys.stderr)
        return 2
    print("\n".join(lines))
    return 0


if __name__ == "__main__":
    sys.exit(main())
