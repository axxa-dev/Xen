#!/usr/bin/env python3
"""Set the development version of every crate in the workspace (D-0040).

    python3 tools/version.py 2      # 0.1.0-dev.2 everywhere
    python3 tools/version.py        # print the current version and check that every manifest and document agrees

The version lives in `[workspace.package]`; workspace crates require each other at exactly that version.
The documents that tell a consumer which release to require name the same version.
Run `cargo update --workspace` afterwards so `Cargo.lock` follows.
"""
import re
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
VERSION = re.compile(r'(?m)^(version\s*=\s*")0\.1\.0-dev\.\d+(")')
REQUIREMENT = re.compile(r'(version\s*=\s*"=)0\.1\.0-dev\.\d+(")')
# Documents that tell a consumer which release to require. Every development version they name is the current one.
DOCUMENTS = (".github/README.md", "skills/xen/SKILL.md", "site/index.html", "site/try.html")
NAMED = re.compile(r"0\.1\.0-dev\.\d+")


def manifests():
    members = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["members"]
    return [ROOT / "Cargo.toml"] + [ROOT / member / "Cargo.toml" for member in members]


def current():
    return tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]


def check():
    version = current()
    wrong = []
    for path in manifests():
        manifest = tomllib.loads(path.read_text())
        tables = [manifest.get("dependencies", {}), manifest.get("dev-dependencies", {})]
        tables += [t.get("dependencies", {}) for t in manifest.get("target", {}).values()]
        for table in tables:
            for name, spec in table.items():
                if isinstance(spec, dict) and "path" in spec and spec.get("version") != f"={version}":
                    wrong.append(f"{path.relative_to(ROOT)}: {name} requires {spec.get('version')!r}")
    for name in DOCUMENTS:
        for other in sorted(set(NAMED.findall((ROOT / name).read_text())) - {version}):
            wrong.append(f"{name}: names {other}")
    return version, wrong


def main():
    if len(sys.argv) == 1:
        version, wrong = check()
        print(version)
        for line in wrong:
            print(line, file=sys.stderr)
        return 1 if wrong else 0
    if len(sys.argv) != 2 or not sys.argv[1].isdigit() or sys.argv[1].startswith("0"):
        print(__doc__, file=sys.stderr)
        return 2
    version = f"0.1.0-dev.{sys.argv[1]}"
    for path in manifests():
        text = path.read_text()
        if path == ROOT / "Cargo.toml":
            text, count = VERSION.subn(rf"\g<1>{version}\g<2>", text, count=1)
            if count != 1:
                print("the workspace version was not found", file=sys.stderr)
                return 1
        path.write_text(REQUIREMENT.sub(rf"\g<1>{version}\g<2>", text))
    for name in DOCUMENTS:
        path = ROOT / name
        path.write_text(NAMED.sub(version, path.read_text()))
    found, wrong = check()
    if found != version or wrong:
        print("\n".join(wrong) or f"the workspace version is {found}", file=sys.stderr)
        return 1
    print(version)
    return 0


if __name__ == "__main__":
    sys.exit(main())
