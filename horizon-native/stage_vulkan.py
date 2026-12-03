# SPDX-License-Identifier: LGPL-3.0-or-later
"""Apply Caustica's Vulkan hook to a staged source tree at the pinned revision."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess


def stage(workspace: Path) -> None:
    workspace = workspace.resolve()
    root = Path(__file__).resolve().parent
    revision = json.loads((root / "horizon-native.json").read_text())["horizon"]
    if (workspace / ".horizon-revision").read_text().strip() != revision:
        raise SystemExit(f"Caustica expects Horizon source revision {revision}")

    module = workspace / "third_party/wgpu-hal/src/vulkan/adapter/caustica.rs"
    if module.exists():
        raise SystemExit(f"Vulkan module already exists at {module}")

    # The staged source is often a subdirectory of the Caustica checkout. Apply
    # paths relative to the staged tree, without discovering Caustica's index.
    env = {**os.environ, "GIT_CEILING_DIRECTORIES": str(workspace.parent)}
    patches = [root / "vulkan/horizon.patch", root / "vulkan/live.patch"]
    lock = root / "vulkan/lock.patch"
    if lock.is_file():
        patches.append(lock)
    command = ["git", "apply", *map(str, patches)]
    subprocess.run([*command, "--check"], cwd=workspace, env=env, check=True)
    module.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(root / "vulkan/device.rs", module)
    try:
        subprocess.run(command, cwd=workspace, env=env, check=True)
    except subprocess.CalledProcessError:
        module.unlink()
        raise
    copy_live_sources(workspace, root)


def copy_live_sources(workspace: Path, root: Path) -> None:
    crate = workspace / "crates/horizon-hdr/src/caustica"
    shutil.copytree(root / "vulkan/live", crate, dirs_exist_ok=True)
    shutil.copyfile(root / "vulkan/live.rs", crate / "mod.rs")
    dest = workspace / "caustica/horizon-native"
    for package in ("core", "backend"):
        shutil.copytree(root / package, dest / package, dirs_exist_ok=True,
                        ignore=shutil.ignore_patterns("target", "examples", "Cargo.lock"))
    shutil.copytree(root.parent / "native", dest.parent / "native", dirs_exist_ok=True,
                    ignore=shutil.ignore_patterns("build", "*.dll", "*.so"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("workspace", type=Path)
    stage(parser.parse_args().workspace)
