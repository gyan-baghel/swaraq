#!/usr/bin/env python3
"""Turn cargo-bundle-licenses' JSON into one readable file: every crate, its licence names, then each
distinct licence text once with the crates that use it. Prints to stdout. Standard library only."""
import json
import sys

data = json.load(open(sys.argv[1], encoding="utf-8"))
libs = sorted(data.get("third_party_libraries", []), key=lambda l: (l["package_name"], l["package_version"]))

print("Third-party Rust libraries linked into vanuku-dictate")
print("=" * 50)
print()
print("The licence text of every library follows the list. Texts that are identical are printed once.")
print()
for lib in libs:
    print(f"{lib['package_name']} {lib['package_version']}: {lib.get('license') or 'see text below'}")

texts = {}
for lib in libs:
    for entry in lib.get("licenses", []):
        text = (entry.get("text") or "").strip()
        if text:
            texts.setdefault(text, []).append(f"{lib['package_name']} {lib['package_version']}")

for n, (text, users) in enumerate(sorted(texts.items(), key=lambda kv: kv[1][0]), 1):
    print()
    print("-" * 78)
    print(f"[{n}] Used by: {', '.join(users)}")
    print("-" * 78)
    print(text)
