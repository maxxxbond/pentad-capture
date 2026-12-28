#!/usr/bin/env python3
"""Make exact-commit checksum-pinned Arch sources, vendoring locked Cargo crates before build."""
from __future__ import annotations

import argparse
import gzip
import hashlib
import io
from pathlib import Path
import re
import subprocess
import tarfile
import tempfile
import tomllib


def git(*args: str) -> bytes:
    return subprocess.check_output(("git", *args), cwd=Path(__file__).resolve().parents[1])


def checksum(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def vendor_archive(raw: bytes, prefix: str, target: Path, offline: bool) -> str:
    """Use Cargo's lock/checksum validation; normalize tar metadata for repeatability."""
    with tempfile.TemporaryDirectory(prefix="capture-vendor-") as temporary:
        temporary = Path(temporary)
        with tarfile.open(fileobj=io.BytesIO(raw)) as archive:
            archive.extractall(temporary, filter="data")
        checkout = temporary / prefix
        manifest = checkout / "native/png-export/Cargo.toml"
        fetch = ["cargo", "fetch", "--locked", "--manifest-path", str(manifest)]
        if offline:
            fetch.append("--offline")
        subprocess.run(fetch, cwd=checkout, check=True)
        bundle = temporary / (prefix + "-cargo-vendor")
        bundle.mkdir()
        subprocess.run(["cargo", "vendor", "--locked", "--offline", "--versioned-dirs",
                        "--manifest-path", str(manifest), str(bundle / "vendor")],
                       cwd=checkout, check=True, stdout=subprocess.DEVNULL)
        (bundle / "config.toml").write_text(
            '[source.crates-io]\nreplace-with = "vendored-sources"\n'
            '[source.vendored-sources]\ndirectory = "native/png-export/vendor"\n')
        buf = io.BytesIO()
        with tarfile.open(fileobj=buf, mode="w", format=tarfile.PAX_FORMAT) as tar:
            for path in [bundle, *sorted(bundle.rglob("*"))]:
                name = str(path.relative_to(temporary))
                info = tar.gettarinfo(str(path), arcname=name)
                if not (info.isfile() or info.isdir()):
                    raise ValueError(f"unexpected file type in Cargo vendor bundle: {name}")
                info.uid = info.gid = 0
                info.uname = info.gname = "root"
                info.mtime = 0
                info.mode = 0o755 if info.isdir() or info.mode & 0o111 else 0o644
                if info.isfile():
                    with path.open("rb") as reader:
                        tar.addfile(info, reader)
                else:
                    tar.addfile(info)
        target.write_bytes(gzip.compress(buf.getvalue(), compresslevel=9, mtime=0))
    return checksum(target)


def prepare(output: Path, ref: str = "HEAD", *, native: bool = True, offline: bool = False) -> None:
    sha = git("rev-parse", "--verify", f"{ref}^{{commit}}").decode().strip()
    metadata = tomllib.loads(git("show", f"{sha}:pyproject.toml").decode())
    version = metadata["project"]["version"]
    if metadata["project"]["name"] != "pentad-capture" or not re.fullmatch(r"\d+\.\d+\.\d+(?:(?:a|b|rc)\d+)?", version):
        raise ValueError("unsupported package name or version")
    output = output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    prefix = f"pentad-capture-{version}"
    archive = output / f"{prefix}.tar.gz"
    # Git supplies normalized paths and its commit timestamp; gzip has no filename or timestamp.
    raw = git("archive", "--format=tar", f"--prefix={prefix}/", sha)
    archive.write_bytes(gzip.compress(raw, compresslevel=9, mtime=0))
    digest = checksum(archive)
    template = "PKGBUILD.in" if native else "PKGBUILD.fallback.in"
    recipe = git("show", f"{sha}:packaging/arch/{template}").decode()
    recipe = recipe.replace("@VERSION@", version).replace("@SHA256@", digest)
    if native:
        vendor = output / f"{prefix}-cargo-vendor.tar.gz"
        vendor_digest = vendor_archive(raw, prefix, vendor, offline)
        recipe = recipe.replace("@VENDOR_SHA256@", vendor_digest)
        print(f"Prepared {vendor.name} from Cargo.lock (sha256: {vendor_digest})")
    (output / "PKGBUILD").write_text(recipe)
    (output / "SOURCE_COMMIT").write_text(sha + "\n")
    print(f"Prepared {archive.name} from {sha} (sha256: {digest})")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--ref", default="HEAD", help="Exact committed revision (default HEAD)")
    parser.add_argument("--fallback", action="store_true", help="Pure-Python candidate, no Cargo required")
    parser.add_argument("--offline", action="store_true", help="Require all locked crates in the existing Cargo cache")
    args = parser.parse_args()
    prepare(args.output, args.ref, native=not args.fallback, offline=args.offline)


if __name__ == "__main__":
    main()
