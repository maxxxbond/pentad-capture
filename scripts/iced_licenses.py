#!/usr/bin/env python3
"""Collect declarations and license/notice files from the exact vendored crates.

Includes all targets (a superset of linked dependencies); not a legal review.
"""
import argparse
import pathlib
import shutil
import tomllib

def collect(vendor: pathlib.Path, destination: pathlib.Path) -> None:
    destination.mkdir(parents=True, exist_ok=True)
    rows = []
    for crate in sorted(vendor.iterdir()):
        if not crate.is_dir():
            continue
        metadata = tomllib.loads((crate / "Cargo.toml").read_text())["package"]
        declared = metadata.get("license", "")
        explicit = metadata.get("license-file", "")
        rows.append(f"{metadata['name']} {metadata['version']}\t{declared}\t{explicit}")
        wanted = set()
        for candidate in crate.rglob("*"):
            if candidate.is_file() and candidate.name.upper().startswith(
                ("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT", "UNLICENSE")
            ):
                wanted.add(candidate)
        if explicit:
            path = crate / explicit
            if path.resolve().is_relative_to(crate.resolve()) and path.is_file():
                wanted.add(path)
        for candidate in sorted(wanted):
            out = destination / crate.name / candidate.relative_to(crate)
            out.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(candidate, out)
    (destination / "DECLARATIONS.tsv").write_text("\n".join(rows) + "\n")

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("vendor", type=pathlib.Path)
    parser.add_argument("destination", type=pathlib.Path)
    args = parser.parse_args()
    collect(args.vendor, args.destination)
