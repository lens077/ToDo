"""Classify changed paths for PR verification, not release authorization."""
import argparse
import os
import subprocess

RUST = {"core", "cli", "sync", "native"}
WEB = {"desktop", "sync_web", "site"}
SPECIAL = {"firefox", "auth", "imgproxy", "sponsor", "bridge", "deploy_review"}
FLAGS = RUST | WEB | SPECIAL | {"unknown", "sponsor_syntax"}


def classify(paths):
    selected = set()
    for p in paths:
        if p.startswith(("crates/todo-core/", ".cargo/")) or p in (
            "Cargo.toml", "Cargo.lock", "rust-toolchain.toml"
        ):
            selected |= RUST
            if p.startswith("crates/todo-core/"):
                selected |= {"desktop", "sync_web"}
        elif p.startswith("crates/todo-cli/"):
            selected |= {"cli", "desktop"}
        elif p.startswith("crates/sync-server/"):
            selected |= {"sync", "native", "sync_web", "desktop"}
        elif p.startswith("apps/desktop/src-tauri/"):
            selected |= {"native", "desktop"}
            if p.startswith("apps/desktop/src-tauri/gen/android/"):
                selected.add("deploy_review")
        elif p.startswith("apps/desktop/"):
            selected.add("desktop")
        elif p.startswith("apps/sync-web/"):
            selected.add("sync_web")
        elif p.startswith("web/"):
            selected.add("site")
            if p.startswith("web/deploy/"):
                selected.add("deploy_review")
        elif p.startswith("apps/sponsor-api/"):
            selected.add("sponsor")
        elif p.startswith("integrations/dsh-todo-browser-firefox/"):
            selected.add("firefox")
        elif p.startswith("integrations/dsh-todo-bridge/"):
            selected.add("bridge")
        elif p.startswith("deploy/virgo-auth/"):
            selected |= {"auth", "imgproxy"}
            if "/chart/" in p or not p.endswith((".go", "go.mod", "go.sum", ".md")):
                selected.add("deploy_review")
        elif p.startswith("deploy/imgproxy/"):
            selected.add("imgproxy")
        elif p.startswith("deploy/"):
            selected.add("deploy_review")
        elif p in ("package.json", "pnpm-lock.yaml", "pnpm-workspace.yaml", ".node-version"):
            selected |= WEB
            selected.add("sponsor_syntax")
        elif p.startswith((".github/", ".githooks/", "scripts/")) or p == "Makefile":
            selected |= RUST | WEB | {"firefox"}
        elif p.lower().endswith(".md") or p.startswith(
            (".virgo/", ".agents/", "virgo-project-contract-spec/")
        ):
            pass  # always-on contract gate
        elif p in (".gitignore", ".dockerignore"):
            selected |= RUST | WEB
        else:
            selected |= RUST | WEB | {"firefox", "unknown"}
        if "/deploy/" in p or p.endswith(".service") or p.startswith(("scripts/build-", "scripts/package-", "scripts/sign-", "scripts/deploy-")) or p in (".github/workflows/release.yml", ".github/workflows/deploy.yml"):
            selected.add("deploy_review")
    return selected


def changed_paths(base, head):
    # --no-renames includes both pre/post paths; NUL handles unusual names.
    raw = subprocess.check_output(
        ["git", "diff", "--name-only", "--no-renames", "-z", base, head, "--"]
    )
    return [os.fsdecode(p) for p in raw.split(b"\0") if p]


PACKAGES = {"core": "todo-core", "cli": "todo-cli", "sync": "sync-server", "native": "todo-desktop"}
OUTPUT_KEYS = FLAGS | {"rust_args", "rust", "node", "pnpm"}


def outputs(flags, *, full_rust=False):
    result = {flag: "true" if flag in flags else "false" for flag in FLAGS}
    result["rust_args"] = "--workspace" if full_rust else " ".join(
        f"-p {PACKAGES[k]}" for k in sorted(RUST & flags)
    )
    result["rust"] = "true" if RUST & flags else "false"
    result["node"] = "true" if WEB & flags or flags & {"firefox", "sponsor", "sponsor_syntax", "bridge"} else "false"
    result["pnpm"] = "true" if flags & {"desktop", "sync_web"} else "false"
    return result


def validate_output(content, *, full_rust=False):
    parsed = {}
    for line in content.splitlines():
        key, sep, value = line.partition("=")
        if not sep or key not in OUTPUT_KEYS or key in parsed:
            raise ValueError(f"invalid scope key: {key!r}")
        parsed[key] = value
    if set(parsed) != OUTPUT_KEYS:
        raise ValueError("incomplete scope output")
    flags = {flag for flag in FLAGS if parsed[flag] == "true"}
    if full_rust and flags != RUST:
        raise ValueError("full Rust scope must select all Rust packages")
    if parsed != outputs(flags, full_rust=full_rust):
        raise ValueError("inconsistent scope values")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--base")
    parser.add_argument("--head", default="HEAD")
    parser.add_argument("--full-rust", action="store_true")
    parser.add_argument("--validate-output")
    args = parser.parse_args()
    if args.validate_output:
        with open(args.validate_output, encoding="utf-8") as path:
            validate_output(path.read(), full_rust=args.full_rust)
        return
    if args.full_rust:
        flags = RUST
    elif args.base:
        flags = classify(changed_paths(args.base, args.head))
    else:
        parser.error("explicit base or --full-rust required")
    for key, value in sorted(outputs(flags, full_rust=args.full_rust).items()):
        print(f"{key}={value}")


if __name__ == "__main__":
    main()
