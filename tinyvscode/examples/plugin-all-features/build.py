#!/usr/bin/env python3
"""Build the example and pure policy through the monorepo build queue."""
import os
from pathlib import Path
import shutil
import subprocess

package = Path(__file__).resolve().parent
repo = package.parents[2]
wrapper = repo / 'packages/octocode-native/scripts/build-slot.cjs'
env = dict(os.environ, OCTOCODE_LANE='plugin-all-features')
subprocess.run(['node', str(wrapper), '--', 'cargo', 'build', '--manifest-path',
                str(package / 'Cargo.toml'), '--target', 'wasm32-unknown-unknown',
                '--release', '--lib', '--example', 'policy'], env=env, check=True)
release = package / 'target/wasm32-unknown-unknown/release'
shutil.copyfile(release / 'plugin_all_features.wasm', package / 'plugin.wasm')
shutil.copyfile(release / 'plugin_all_features.wasm', package / 'headless/plugin.wasm')
(package / 'hooks').mkdir(exist_ok=True)
shutil.copyfile(release / 'examples/policy.wasm', package / 'hooks/policy.wasm')
for variant in [package, package / 'headless']:
    subprocess.run(['node', str(repo / 'tinyvscode/skills/create-plugin/scripts/plugin-tool.mjs'),
                    'validate', '--dir', str(variant)], check=True)
