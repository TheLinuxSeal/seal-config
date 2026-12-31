"""Prints the licenses of everything that is compiled into the sealconf program."""

import json
import subprocess
import sys
from pathlib import Path

HEADER = """\
sealconf is available under the MIT license; see LICENSE. It also contains parts of
the Rust standard library (see THIRD-PARTY-RUST.html), on Linux parts of musl
(https://musl.libc.org, MIT), and the libraries below."""


def run(*command):
    return subprocess.run(command, check=True, capture_output=True, encoding="utf-8").stdout


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    # Includes the libraries that only some systems need.
    tree = run(
        *("cargo", "tree", "--locked", "--package", "sealconf", "--edges", "normal"),
        *("--target", "all", "--prefix", "none", "--format", "{p}"),
    )
    used = {tuple(line.split()[:2]) for line in tree.splitlines()}
    metadata = json.loads(run("cargo", "metadata", "--locked", "--format-version", "1"))

    print(HEADER)
    for package in sorted(metadata["packages"], key=lambda package: package["name"]):
        name, version = package["name"], package["version"]
        if package["source"] is None or (name, f"v{version}") not in used:
            continue
        folder = Path(package["manifest_path"]).parent
        # Fails if a new library does not have this license, which needs a look.
        text = (folder / "LICENSE-MIT").read_text(encoding="utf-8")
        print(f"\n{'=' * 80}\n{name} {version}: {package['license']}\n")
        print(text.strip())


if __name__ == "__main__":
    main()
