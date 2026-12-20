"""Wrap the prebuilt release artifacts without rebuilding the CLI."""

import argparse
import os
import shutil
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory

PLATFORMS = {
    "aarch64-apple-darwin": "macosx_11_0_arm64",
    "x86_64-apple-darwin": "macosx_10_12_x86_64",
    "x86_64-unknown-linux-gnu": "manylinux_2_35_x86_64",
    "aarch64-unknown-linux-gnu": "manylinux_2_35_aarch64",
    "x86_64-pc-windows-msvc": "win_amd64",
}


def build(version: str, binaries: Path, output: Path) -> None:
    source = Path(__file__).resolve().parent
    root = source.parents[1]
    with TemporaryDirectory() as work:
        project = Path(work)
        for name in ("pyproject.toml", "hatch_build.py"):
            shutil.copyfile(source / name, project / name)
        shutil.copyfile(root / "LICENSE", project / "LICENSE")
        readme = (root / "README.md").read_text(encoding="utf-8")
        repo = "https://github.com/0xff-ai/ael"
        readme = readme.replace(
            '"assets/',
            f'"https://raw.githubusercontent.com/0xff-ai/ael/v{version}/assets/',
        )
        readme = readme.replace("(LICENSE)", f"({repo}/blob/v{version}/LICENSE)")
        (project / "README.md").write_text(readme, encoding="utf-8")

        for target, tag in PLATFORMS.items():
            name = "ael.exe" if tag == "win_amd64" else "ael"
            binary = (binaries / target / name).resolve(strict=True)
            # GitHub artifact downloads lose Unix execute bits.
            if name == "ael":
                binary.chmod(0o755)
            subprocess.run(
                ["uv", "build", "--wheel", str(project), "--out-dir", str(output)],
                env=dict(
                    os.environ,
                    AEL_RELEASE_VERSION=version,
                    AEL_WHEEL_TAG=tag,
                    AEL_BINARY_PATH=str(binary),
                ),
                check=True,
            )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True)
    parser.add_argument("--binaries-dir", type=Path, required=True)
    parser.add_argument("--output-dir", type=Path, default=Path("dist/pypi"))
    args = parser.parse_args()
    build(args.version, args.binaries_dir, args.output_dir)
