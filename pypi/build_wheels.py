"""Build PyPI wheels for all AEL release targets using hatchling."""

from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class PlatformTarget:
    rust_target: str
    wheel_tag: str
    binary_name: str


PLATFORMS: tuple[PlatformTarget, ...] = (
    PlatformTarget("aarch64-apple-darwin", "macosx_11_0_arm64", "ael"),
    PlatformTarget("x86_64-apple-darwin", "macosx_10_12_x86_64", "ael"),
    PlatformTarget("x86_64-unknown-linux-gnu", "manylinux_2_35_x86_64", "ael"),
    PlatformTarget("aarch64-unknown-linux-gnu", "manylinux_2_35_aarch64", "ael"),
    PlatformTarget("x86_64-pc-windows-msvc", "win_amd64", "ael.exe"),
)

_SEMVER_RE = re.compile(
    r"^(?P<major>0|[1-9]\d*)\.(?P<minor>0|[1-9]\d*)\.(?P<patch>0|[1-9]\d*)"
    r"(?:-(?P<pre>[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?"
    r"(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$"
)
_PRERELEASE_MAP = {
    "a": "a",
    "alpha": "a",
    "b": "b",
    "beta": "b",
    "rc": "rc",
    "dev": ".dev",
}


def semver_to_pep440(version: str) -> str:
    """Convert a SemVer release version to a PEP 440 version string."""
    match = _SEMVER_RE.match(version)
    if not match:
        raise ValueError(f"Invalid SemVer version: {version!r}")

    base = f"{match.group('major')}.{match.group('minor')}.{match.group('patch')}"
    prerelease = match.group("pre")
    if not prerelease:
        return base

    parts = prerelease.split(".")
    label = _PRERELEASE_MAP.get(parts[0].lower())
    if label is None:
        raise ValueError(f"Unsupported SemVer prerelease identifier in {version!r}")

    if len(parts) == 1:
        return f"{base}{label}0"
    if len(parts) == 2 and parts[1].isdigit():
        return f"{base}{label}{int(parts[1])}"
    raise ValueError(f"Unsupported SemVer prerelease format in {version!r}")


def build_all_wheels(
    *,
    version: str,
    binaries_dir: Path,
    output_dir: Path,
) -> list[Path]:
    """Build wheels for all supported AEL release targets via uv + hatchling."""
    pep440_version = semver_to_pep440(version)
    pypi_dir = Path(__file__).resolve().parent
    repo_root = pypi_dir.parent
    staged_license = pypi_dir / "LICENSE"

    for target in PLATFORMS:
        binary_path = binaries_dir / target.rust_target / target.binary_name
        if not binary_path.is_file():
            raise FileNotFoundError(f"Expected a binary file at {binary_path}")

    output_dir.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(repo_root / "LICENSE", staged_license)
    try:
        wheels: list[Path] = []
        for target in PLATFORMS:
            binary_path = (binaries_dir / target.rust_target / target.binary_name).resolve()
            env = {
                **os.environ,
                "AEL_RELEASE_VERSION": version,
                "AEL_PEP440_VERSION": pep440_version,
                "AEL_WHEEL_TAG": target.wheel_tag,
                "AEL_BINARY_PATH": str(binary_path),
            }
            subprocess.run(
                ["uv", "build", "--wheel", str(pypi_dir), "--out-dir", str(output_dir)],
                check=True,
                env=env,
            )
            wheel_path = output_dir / f"ael-{pep440_version}-py3-none-{target.wheel_tag}.whl"
            wheels.append(wheel_path)
        return wheels
    finally:
        staged_license.unlink(missing_ok=True)


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Build PyPI wheels from prebuilt AEL release binaries.",
    )
    parser.add_argument("--version", required=True, help="Release SemVer version (without leading v).")
    parser.add_argument(
        "--binaries-dir",
        required=True,
        type=Path,
        help="Directory containing <rust-target>/ael[.exe] binaries.",
    )
    parser.add_argument(
        "--output-dir",
        default=Path("dist/pypi"),
        type=Path,
        help="Directory where .whl files will be written (default: dist/pypi).",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    wheels = build_all_wheels(
        version=args.version,
        binaries_dir=args.binaries_dir,
        output_dir=args.output_dir,
    )
    for wheel in wheels:
        print(wheel)
    return 0


if __name__ == "__main__":
    sys.exit(main())
