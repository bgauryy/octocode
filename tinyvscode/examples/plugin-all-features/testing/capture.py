#!/usr/bin/env python3
"""Capture a scripted editor build in an isolated home; never install in personal settings."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

package = Path(__file__).resolve().parents[1]
repo = package.parents[2]
binary = Path(sys.argv[1]).resolve()
work = repo / '.octocode/tmp/feature-lab-capture'
home = work / 'home'
workspace = work / 'workspace'
workspace.mkdir(parents=True, exist_ok=True)
home.mkdir(exist_ok=True)
(home / 'config.toml').write_text('theme = "Dark"\n')
shutil.copyfile(package / 'fixture.afdemo', workspace / 'fixture.afdemo')
spec = work / 'demo.code-workspace'
spec.write_text(json.dumps({'folders': [{'path': str(workspace), 'name': 'Feature Lab'}]}))
env = dict(os.environ, TINYEDITOR_HOME=str(home), GIT_CEILING_DIRECTORIES=str(work),
           TINYEDITOR_BUDGET_INPUT='isolated')
subprocess.run([str(binary), '--plugin', 'install', '--yes', str(package)], env=env, check=True)
modifier = 'cmd' if sys.platform == 'darwin' else 'ctrl'
for name, command in [('panels', 'show'), ('form', 'open_form')]:
    image = work / f'{name}.png'
    env.update(TINYEDITOR_SMOKE=str(image), TINYEDITOR_SMOKE_FILE='fixture.afdemo',
               TINYEDITOR_SMOKE_VIEW='plugins',
               TINYEDITOR_SMOKE_ACTION=f'plugin:all-features.{command};;key:{modifier}+W;;key:{modifier}+J')
    with (work / f'{name}.log').open('w') as log:
        run = subprocess.Popen([str(binary), '--new-window', '--trust', str(spec)],
                               cwd=workspace, env=env, stdout=log, stderr=log)
        try:
            run.wait(timeout=45)
        finally:
            if run.poll() is None:
                run.terminate()
                run.wait(timeout=10)
    if not image.exists():
        raise SystemExit(f'No screenshot: use a build with --features scripted; see {work / (name + ".log")}')
    print(image)
