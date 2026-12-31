"""Credential-free, execution-free syntax checks for separately reviewed surfaces."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import xml.etree.ElementTree as ET

CHARTS = (
    "apps/sponsor-api/deploy/chart/sponsor-api",
    "apps/sync-server/deploy/chart/todo-sync",
    "deploy/virgo-auth/chart/virgo-auth",
    "web/deploy/chart/virgo",
)


def tracked(prefix):
    raw = subprocess.check_output(["git", "ls-files", "-z", "--", prefix])
    return [Path(os.fsdecode(p)) for p in raw.split(b"\0") if p]


def run(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


# Use Virgo's existing pinned esbuild version as a standalone TS parser.
# A syntax-only transpilation without bundling does not resolve or execute imports.
def check(scope):
    counts = 0
    if scope in ("bridge", "sponsor"):
        prefix = "integrations/dsh-todo-bridge" if scope == "bridge" else "apps/sponsor-api"
        if scope == "bridge":
            version = subprocess.check_output(["esbuild", "--version"], text=True).strip()
            if version != "0.28.2":
                raise RuntimeError(f"expected esbuild 0.28.2, got {version}")
        for path in tracked(prefix):
            if path.suffix == ".ts":
                run("esbuild", str(path), "--format=esm", "--log-level=error", stdout=subprocess.DEVNULL)
                counts += 1
            elif path.suffix in (".js", ".mjs"):
                run("node", "--check", str(path))
                counts += 1
            elif path.suffix == ".json":
                json.loads(path.read_text(encoding="utf-8"))
                counts += 1
    elif scope == "deploy":
        for path in tracked("apps/desktop/src-tauri"):
            if path.suffix == ".xml":
                ET.parse(path)
                counts += 1
            elif path.suffix == ".json":
                json.loads(path.read_text(encoding="utf-8"))
                counts += 1
        for prefix in ("scripts", "deploy"):
            for path in tracked(prefix):
                if path.suffix == ".sh":
                    run("bash", "-n", str(path))
                    counts += 1
        # Helm local rendering is not a server-side validation/deployment.
        # The four small checked-in charts have no external dependency fetch.
        for chart in CHARTS:
            run("helm", "lint", chart, "-f", f"{chart}/values-prod.yaml")
            run("helm", "template", "pr-review", chart, "-f", f"{chart}/values-prod.yaml",
                stdout=subprocess.DEVNULL)
            counts += 1
    if counts == 0:
        raise RuntimeError(f"empty static scope: {scope}")
    print(f"{scope}: {counts} syntax/lint checks; no runtime, signing or deployment")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("scope", choices=("bridge", "sponsor", "deploy"))
    check(parser.parse_args().scope)
