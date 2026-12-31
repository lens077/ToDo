#!/usr/bin/env python3
"""Sumery web security release checks, stdlib only. JSON output, nonzero on failure."""
import argparse
import json
import re
import sys
from pathlib import Path
from urllib.request import Request, build_opener, HTTPRedirectHandler
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit

CONSUMED = {"cloudflare": {"_headers", "_redirects"}, "edgeone": {"edgeone.json"}, "static": set()}
PRIVATE_NAMES = {".git", ".svn", ".hg", ".ssh", ".aws", "id_rsa", "id_ed25519", "credentials.json", "secrets.json", "docker-compose.yml", "docker-compose.yaml"}
CONFIG_NAMES = {"_headers", "_redirects", "edgeone.json", "netlify.toml", "esa.jsonc"}

def artifact(root, platform, allowed):
    findings = []
    if not root.is_dir() or not any(root.iterdir()):
        return [{"id": "ARTIFACT_MISSING", "path": str(root)}]
    for p in sorted(root.rglob("*")):
        rel = p.relative_to(root).as_posix()
        n = p.name.lower()
        if p.is_symlink():
            findings.append({"id": "SYMLINK", "path": rel})
            continue
        if n in PRIVATE_NAMES or n == ".env" or n.startswith(".env.") or n.endswith((".pem", ".key", ".p12", ".pfx", ".sql", ".sqlite", ".sqlite3", ".bak", ".map")):
            findings.append({"id": "PRIVATE_ARTIFACT", "path": rel})
        elif p.is_file() and n in CONFIG_NAMES and not (rel == n and n in CONSUMED[platform]):
            findings.append({"id": "UNCONSUMED_CONFIG", "path": rel})
        elif p.is_file() and n in {"readme.md", "readme.txt", "readme", "changelog.md"} and rel not in allowed:
            findings.append({"id": "UNREVIEWED_DOCUMENT", "path": rel})
    return findings

def headers(values, profile):
    out = []
    def require(name, predicate):
        v = values.get(name)
        if v is None or not predicate(v):
            out.append({"id": "HEADER", "name": name})
    require("strict-transport-security", lambda x: bool(re.search(r"(?:^|;)\s*max-age\s*=\s*[1-9]\d*(?:\s*;|\s*$)", x, re.I)))
    require("x-content-type-options", lambda x: x.strip().lower() == "nosniff")
    require("referrer-policy", lambda x: x.strip().lower() in {"no-referrer", "same-origin", "strict-origin", "strict-origin-when-cross-origin"})
    if profile == "html":
        csp = values.get("content-security-policy", "")
        directives = {s.strip().split()[0].lower(): s.strip().split()[1:] for s in csp.split(";") if s.strip()}
        if not csp or not ("default-src" in directives or "script-src" in directives):
            out.append({"id": "HEADER", "name": "content-security-policy"})
        frame = directives.get("frame-ancestors", [])
        if not (frame in [["'none'"], ["'self'"]] or values.get("x-frame-options", "").strip().upper() in {"DENY", "SAMEORIGIN"}):
            out.append({"id": "HEADER", "name": "frame-ancestors / x-frame-options"})
        require("permissions-policy", lambda x: bool(x.strip()))
    return out

class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None

def http_check(url, profile):
    parts = urlsplit(url)
    if parts.scheme != "https" or not parts.hostname or parts.username or parts.password or parts.query or parts.fragment:
        raise ValueError("Use an explicit HTTPS endpoint without credentials, query or fragment")
    try:
        with build_opener(NoRedirect).open(Request(url, headers={"User-Agent": "Sumery-Security-Check/1.0"}), timeout=12) as resp:
            if not 200 <= resp.status < 300:
                return [{"id": "HTTP_STATUS", "status": resp.status}]
            if profile == "html" and resp.headers.get_content_type() != "text/html":
                return [{"id": "UNEXPECTED_CONTENT_TYPE"}]
            vals = {}
            for k in resp.headers.keys():
                if k.lower() in vals:
                    continue
                vs = resp.headers.get_all(k)
                if len(vs) > 1 and k.lower() in {"strict-transport-security", "x-content-type-options", "x-frame-options", "referrer-policy", "content-security-policy", "permissions-policy"}:
                    return [{"id": "DUPLICATE_HEADER", "name": k.lower()}]
                vals[k.lower()] = vs[0]
            return headers(vals, profile)
    except HTTPError as exc:
        return [{"id": "HTTP_STATUS", "status": exc.code}]
    except (URLError, TimeoutError, OSError) as exc:
        return [{"id": "HTTP_UNAVAILABLE", "error_type": type(exc).__name__}]

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="mode", required=True)
    art = sub.add_parser("artifact")
    art.add_argument("root", type=Path)
    art.add_argument("--platform", choices=sorted(CONSUMED), default="static")
    art.add_argument("--allow-public-doc", action="append", default=[])
    http = sub.add_parser("http")
    http.add_argument("url")
    http.add_argument("--profile", choices=["html", "api"], default="html")
    args = parser.parse_args()
    try:
        findings = artifact(args.root, args.platform, set(args.allow_public_doc)) if args.mode == "artifact" else http_check(args.url, args.profile)
    except (OSError, ValueError) as exc:
        findings = [{"id": "CHECK_ERROR", "error_type": type(exc).__name__}]
    unknown = any(x["id"] in {"HTTP_UNAVAILABLE", "HTTP_STATUS", "UNEXPECTED_CONTENT_TYPE", "CHECK_ERROR", "ARTIFACT_MISSING"} for x in findings)
    print(json.dumps({"status": "UNKNOWN" if unknown else "FAIL" if findings else "PASS", "mode": args.mode, "findings": findings}, ensure_ascii=False, indent=2))
    return 2 if unknown else int(bool(findings))

if __name__ == "__main__":
    sys.exit(main())
