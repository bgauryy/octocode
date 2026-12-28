"""Verify a local npm tarball installation in fresh CLI and stdio environments.

The installed tree may live below a workspace. Reject module resolution outside
that install, including real paths of symlinks. No developer executable override.
Run with the same Python environment as startup.py.
"""
import argparse
import base64
import hashlib
import json
import os
import subprocess
import tomllib
from pathlib import Path

from build import ROOT, sha
from mcp_compare import server
from score import normalize
from startup import OBSERVER, PAIR, SOURCE, check_callers, observe, verify_image

GRAPH = "@octocodeai/octocode-graph"
MCP = "@octocodeai/octocode-mcp"


def read(path):
    return json.loads(path.read_bytes())


def boundary(folder, modules):
    """Install a synchronous resolution hook for ESM and CommonJS, including lazy imports."""
    guard = folder / "boundary.mjs"
    guard.write_text(f"""
import {json.dumps(OBSERVER.as_uri())};
import {{ registerHooks }} from 'node:module';
import {{ realpathSync }} from 'node:fs';
import {{ fileURLToPath }} from 'node:url';
const root = {json.dumps(str(modules) + os.sep)};
registerHooks({{
  resolve(specifier, context, next) {{
    const result = next(specifier, context);
    if (!result.url.startsWith('node:') &&
        !realpathSync(fileURLToPath(result.url)).startsWith(root)) {{
      throw new Error('Dependency outside the packed installation');
    }}
    return result;
  }}
}});
""")
    return "--no-global-search-paths --import=" + guard.as_uri()


def verify_manifest(install, image, runtime_only):
    modules = install / "node_modules"
    native = ROOT / "packages/octocode-native"
    wanted = tomllib.loads((native / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    graph, launcher, platform = [read(root / "package.json") for root in (modules / GRAPH, modules / MCP, image.parent)]
    targets = [read(path) for path in (native / "npm").glob("*/package.json")]
    pins = {k: v for k, v in launcher["optionalDependencies"].items() if k.startswith("@octocodeai/octocode-native-")}
    if (not targets or pins != {pkg["name"]: wanted for pkg in targets}
            or any(pkg["version"] != wanted for pkg in [*targets, launcher, platform])
            or platform["name"] not in pins or launcher["name"] != MCP or graph["name"] != GRAPH):
        raise ValueError("Launcher, platform and Rust versions disagree")
    lock = read(install / "package-lock.json")["packages"]
    archives = {}
    for pkg in [graph, launcher, platform]:
        name = pkg["name"]
        base = modules / name
        if base.resolve(strict=True) != base:
            raise ValueError("Workspace symlink or external dependency")
        entry = lock["node_modules/" + name]
        if entry["version"] != pkg["version"] or not entry["resolved"].startswith("file:"):
            raise ValueError("Expected local tarballs with matching versions")
        tar = (install / entry["resolved"][5:]).resolve(strict=True)
        if tar.parent != install or tar.suffix != ".tgz":
            raise ValueError("Tarball outside install root")
        with tar.open("rb") as stream:
            integrity = hashlib.file_digest(stream, "sha512").digest()
        if "sha512-" + base64.b64encode(integrity).decode() != entry["integrity"]:
            raise ValueError("Tarball differs from installed lock")
        with tar.open("rb") as stream:
            archives[name] = hashlib.file_digest(stream, "sha256").hexdigest()
        for key, spec in pkg.get("exports", {}).items():
            if runtime_only and key == "./skill":
                continue
            for target in [spec] if isinstance(spec, str) else spec.values():
                path = (base / target).resolve()
                if not path.is_relative_to(base) or not path.is_file():
                    raise ValueError(f"Invalid export {name} {key}")
    return dict(graph=graph["version"], requires=graph["dependencies"][MCP], launcher=wanted,
                platform=platform["name"], platform_pins=pins, archive_sha256=archives,
                runtime_only=runtime_only)


def run(args):
    install, out = args.install.resolve(strict=True), args.out.resolve()
    out.mkdir(parents=True)
    modules = install / "node_modules"
    cli, mcp = [modules / ".bin" / name for name in ("octocode-graph", "octocode-mcp")]
    for entry, package in [(cli, GRAPH), (mcp, MCP)]:
        if not entry.resolve(strict=True).is_relative_to(modules / package) or not os.access(entry, os.X_OK):
            raise ValueError("Missing installed command")
    env = dict(PATH=os.environ["PATH"], HOME=str(out), TMPDIR=str(out), OCTOCODE_LANE="graph-package")
    deps = json.loads(subprocess.check_output(["npm", "ls", "--all", "--json", "--offline"],
                     cwd=install, env=dict(env, npm_config_cache=str(out / "npm"))))["dependencies"]
    env["NODE_OPTIONS"] = boundary(out, modules)
    pin = read(args.pin)
    catalog = json.loads(subprocess.check_output([mcp, "schema", "--view", "full", "--json"], cwd=install, env=env))
    image = Path(catalog["executable"]).resolve(strict=True)
    if image.parent.parent != modules / "@octocodeai":
        raise ValueError("Launcher did not resolve the installed platform")
    verify_image(image, pin["sha256"])
    report = verify_manifest(install, image, args.runtime_only)
    if (deps[GRAPH]["dependencies"][MCP]["version"] != report["launcher"]
            or deps[MCP]["dependencies"][report["platform"]]["version"] != report["launcher"]):
        raise ValueError("Incompatible installed versions")
    version = subprocess.check_output([mcp, "--version"], cwd=install, env=env, text=True).split()[-1]
    if version != pin["version"] or version.split("+")[0] != report["launcher"]:
        raise ValueError("Launcher version does not match pin")
    caps = catalog["grammarCapabilities"]
    languages = {g["language"]: dict(id=g["languageId"], extensions=g["extensions"])
                 for g in caps if g["graphFacts"]}
    if "py" not in languages.get("Python", {}).get("extensions", []):
        raise ValueError("Missing Python graph support")
    report.update(version=version, native_sha256=pin["sha256"], graph_languages=languages,
                  grammar_sha256=sha(json.dumps(caps, sort_keys=True).encode()))
    for interface in ("cli", "mcp"):
        folder = out / interface
        repo = folder / "repo"
        for name in ["repo/.git/objects", "repo/.git/refs", "home", "temp"]:
            (folder / name).mkdir(parents=True)
        (repo / ".git/HEAD").write_text("ref: refs/heads/main\n")
        (repo / "entry.py").write_bytes(SOURCE)
        child = dict(env, HOME=str(folder / "home"), TMPDIR=str(folder / "temp"),
                     OCTOCODE_HOME=str(folder / "home/.octocode"))
        query = "callers entry.py#leaf"
        errors = folder / (interface + ".err")
        if interface == "cli":
            with errors.open("w") as stderr:
                def invoke(*args):
                    return json.loads(subprocess.check_output([cli, *args, "--json"], cwd=repo, env=child, stderr=stderr))

                build = invoke("build_graph", "--path", ".", "--lsp", "off")
                answer = invoke("query_graph", "--result", build["result"], "--query", query)
        else:
            with server(folder, pin, cli, None, env=child) as (send, _):
                def call(name, **arguments):
                    result, _ = send("tools/call", dict(name=name, arguments=arguments))
                    return result["structuredContent"]

                build = call("build_graph", path=str(repo), lsp="off")
                answer = call("query_graph", result=build["result"], query=query)
        result = Path(build["result"]).resolve(strict=True)
        if not result.is_relative_to(repo) or build["lsp"] != "off" or build["cache"]["chunks"]["hit"]:
            raise ValueError("First build must use the fresh repository with LSP disabled")
        _, edges = normalize(read(result / "data.json"), "octocode")
        if edges.get(PAIR) != {2} or (repo / "entry.py").read_bytes() != SOURCE:
            raise ValueError("Unexpected call site or changed source")
        check_callers(answer)
        private = folder / "home/.octocode/cache/pinned-cli" / pin["sha256"]
        children, schemas = observe(errors.read_text(), image, private)
        report[interface] = dict(files=build["files"], calls=build["calls"], caller_lines=sorted(edges[PAIR]),
                                 native_calls=children, schema_calls=schemas, chunk_hits=build["cache"]["chunks"]["hit"])
    (out / "receipt.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("install", type=Path, help="npm project with local tarballs, lock and node_modules")
    parser.add_argument("pin", type=Path, help="dev pin receipt")
    parser.add_argument("out", type=Path, help="new probe directory")
    parser.add_argument("--runtime-only", action="store_true", help="baseline omits Graph skill")
    run(parser.parse_args())
