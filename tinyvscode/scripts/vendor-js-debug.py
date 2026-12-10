#!/usr/bin/env python3
"""Reproduce the pinned built-in JS debugger runtime; retain all runtime code and license."""
import hashlib
import pathlib
import subprocess
import tarfile
import zipfile

VERSION = "1.140.1"
SHA256 = "c72fab31bcbfdce6ad1f42adfd28eff8d4681dd3b03b5e2e6f9e72e6f9927faf"
ROOT = pathlib.Path(__file__).resolve().parents[1]
SCRATCH = ROOT.parent / ".octocode/tmp/tiny-js-debug"
SCRATCH.mkdir(parents=True, exist_ok=True)
archive = SCRATCH / "upstream.tar.gz"
if not archive.exists():
    subprocess.run(["curl", "--fail", "--location", "--proto", "=https", "--output", str(archive),
        f"https://github.com/microsoft/vscode-js-debug/releases/download/v{VERSION}/js-debug-dap-v{VERSION}.tar.gz"], check=True)
assert hashlib.sha256(archive.read_bytes()).hexdigest() == SHA256, "upstream checksum mismatch"
assets = ROOT / "crates/tiny-lsp/assets"
with tarfile.open(archive) as upstream:
    files = sorted((m for m in upstream.getmembers() if m.isfile()), key=lambda m: m.name)
    for platform in ["common", "win32-x64", "win32-arm64"]:
        dest = assets / f"js-debug-{VERSION}-{platform}.zip"
        with zipfile.ZipFile(dest, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as output:
            for entry in files:
                native = entry.name.endswith(".node")
                include = (entry.name.startswith("js-debug/src/") and not native or entry.name in
                    ["js-debug/LICENSE", "js-debug/package.nls.json"]) if platform == "common" else native and platform in entry.name
                if include:
                    assert not entry.name.startswith("/") and ".." not in pathlib.PurePosixPath(entry.name).parts
                    info = zipfile.ZipInfo(entry.name, (2026, 1, 1, 0, 0, 0))
                    info.compress_type = zipfile.ZIP_DEFLATED
                    output.writestr(info, upstream.extractfile(entry).read())
        print(dest.name, dest.stat().st_size, "bytes")
