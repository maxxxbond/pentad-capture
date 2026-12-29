#!/usr/bin/env python3
"""Stage exact-commit sources for the separately packaged Rust/iced alpha."""
from __future__ import annotations

import argparse
import gzip
import hashlib
import pathlib
import re
import subprocess
import tarfile
import tempfile
import tomllib

ROOT = pathlib.Path(__file__).resolve().parents[1]
NAME = "pentad-capture-iced"
MANIFEST = "native/iced-editor/Cargo.toml"


def git(*args: str) -> bytes:
    return subprocess.check_output(("git", *args), cwd=ROOT)


def sha256(path: pathlib.Path) -> str:
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def arch_version(version: str) -> str:
    # Hyphens are not legal in pkgver. Preserve the prerelease ordering.
    match = re.fullmatch(r"(\d+\.\d+\.\d+)-(alpha|beta|rc)\.(\d+)", version)
    if not match:
        raise ValueError(f"Expected an explicit iced prerelease version, got {version!r}")
    return "".join(match.groups())


def normalized_vendor(source: pathlib.Path, target: pathlib.Path) -> None:
    """Stream rather than materialize the entire iced dependency archive in memory."""
    with target.open("wb") as stream, gzip.GzipFile(
        filename="", mode="wb", fileobj=stream, compresslevel=6, mtime=0
    ) as compressed, tarfile.open(fileobj=compressed, mode="w|", format=tarfile.PAX_FORMAT) as tar:
        for path in (source, *sorted(source.rglob("*"))):
            info = tar.gettarinfo(str(path), arcname=str(path.relative_to(source.parent)))
            if not (info.isfile() or info.isdir()):
                raise ValueError(f"Unexpected vendor entry: {path}")
            info.uid = info.gid = 0
            info.uname = info.gname = "root"
            info.mtime = 0
            info.mode = 0o755 if info.isdir() or info.mode & 0o111 else 0o644
            if info.isfile():
                with path.open("rb") as reader:
                    tar.addfile(info, reader)
            else:
                tar.addfile(info)


def prepare(output: pathlib.Path, ref: str, offline: bool) -> None:
    sha = git("rev-parse", "--verify", f"{ref}^{{commit}}").decode().strip()
    meta = tomllib.loads(git("show", f"{sha}:{MANIFEST}").decode())["package"]
    if meta["name"] != NAME:
        raise ValueError("Unexpected iced package name")
    version = arch_version(meta["version"])
    output = output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    prefix = f"{NAME}-{version}"
    source = output / f"{prefix}.tar.gz"
    source.write_bytes(gzip.compress(git("archive", "--format=tar", f"--prefix={prefix}/", sha),
                                     compresslevel=9, mtime=0))
    with tempfile.TemporaryDirectory(prefix="capture-iced-vendor-") as directory:
        temporary = pathlib.Path(directory)
        with tarfile.open(source) as tar:
            tar.extractall(temporary, filter="data")
        checkout = temporary / prefix
        vendor = temporary / f"{prefix}-cargo-vendor"
        vendor.mkdir()
        manifest = checkout / MANIFEST
        fetch = ["cargo", "fetch", "--locked", "--manifest-path", str(manifest)]
        if offline:
            fetch.append("--offline")
        subprocess.run(fetch, cwd=checkout, check=True)
        subprocess.run(["cargo", "vendor", "--locked", "--offline", "--versioned-dirs",
                        "--manifest-path", str(manifest), str(vendor / "vendor")],
                       cwd=checkout, check=True, stdout=subprocess.DEVNULL)
        (vendor / "config.toml").write_text(
            '[source.crates-io]\nreplace-with = "vendored-sources"\n'
            '[source.vendored-sources]\ndirectory = "native/iced-editor/vendor"\n'
        )
        vendor_archive = output / f"{prefix}-cargo-vendor.tar.gz"
        normalized_vendor(vendor, vendor_archive)
    recipe = git("show", f"{sha}:packaging/arch/PKGBUILD.iced.in").decode()
    for key, value in {
        "@VERSION@": version,
        "@SHA256@": sha256(source),
        "@VENDOR_SHA256@": sha256(vendor_archive),
    }.items():
        recipe = recipe.replace(key, value)
    (output / "PKGBUILD").write_text(recipe)
    (output / "SOURCE_COMMIT").write_text(sha + "\n")
    print(f"Prepared {NAME} {meta['version']} from {sha} (Arch pkgver {version})")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=pathlib.Path, required=True)
    parser.add_argument("--ref", default="HEAD")
    parser.add_argument("--offline", action="store_true")
    args = parser.parse_args()
    prepare(args.output, args.ref, args.offline)


if __name__ == "__main__":
    main()
