#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
node build.mjs
python3 ../scripts/web-security-check.py artifact dist
cp -R dist/. "$stage/"
cp public/_headers "$stage/_headers"
python3 ../scripts/web-security-check.py artifact "$stage" --platform cloudflare
case "${1-}" in --) shift ;; esac
if [ "$#" -eq 0 ]; then set -- --project-name=virgo-overseas; fi
pnpm dlx wrangler@4.152.0 pages deploy "$stage" --branch=main "$@"
