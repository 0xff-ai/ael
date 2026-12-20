import os
from pathlib import Path

from hatchling.builders.hooks.plugin.interface import BuildHookInterface


class AelWheelBuildHook(BuildHookInterface):
    """Install the native CLI in the environment's scripts directory."""

    def initialize(self, version: str, build_data: dict) -> None:
        binary = Path(os.environ["AEL_BINARY_PATH"])
        build_data["pure_python"] = False
        build_data["tag"] = f"py3-none-{os.environ['AEL_WHEEL_TAG']}"
        build_data["shared_scripts"][str(binary)] = binary.name
