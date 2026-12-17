import os
import re
from pathlib import Path

from hatchling.builders.hooks.plugin.interface import BuildHookInterface
from hatchling.metadata.plugin.interface import MetadataHookInterface


def render_readme(*, readme_text: str, version: str) -> str:
    """Rewrite relative README asset and license links for PyPI rendering."""
    raw_assets_base = f"https://raw.githubusercontent.com/0xff-ai/ael/v{version}/assets/"
    rendered = re.sub(r'(src(?:set)?=")assets/', rf"\1{raw_assets_base}", readme_text)
    return rendered.replace(
        "(LICENSE)",
        f"(https://github.com/0xff-ai/ael/blob/v{version}/LICENSE)",
    )


class AelMetadataHook(MetadataHookInterface):
    """Populate dynamic README with absolute GitHub asset links for the release tag."""

    def update(self, metadata: dict) -> None:
        version = os.environ["AEL_RELEASE_VERSION"]
        repo_root = Path(self.root).parent
        readme = (repo_root / "README.md").read_text(encoding="utf-8")
        metadata["readme"] = {
            "content-type": "text/markdown",
            "text": render_readme(readme_text=readme, version=version),
        }


class AelWheelBuildHook(BuildHookInterface):
    """Attach the prebuilt binary as a wheel script and set the platform tag."""

    def initialize(self, version: str, build_data: dict) -> None:
        del version
        binary_path = Path(os.environ["AEL_BINARY_PATH"]).resolve()
        if not binary_path.is_file():
            raise FileNotFoundError(f"Expected a binary file at {binary_path}")

        wheel_tag = os.environ["AEL_WHEEL_TAG"]
        build_data["pure_python"] = False
        build_data["tag"] = f"py3-none-{wheel_tag}"
        build_data["shared_scripts"][str(binary_path)] = binary_path.name
