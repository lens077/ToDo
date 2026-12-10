#!/usr/bin/env python3
"""Write the site image tag into values-prod.yaml.

Usage: write-site-image-tag.py <sha> <digest>

The tag is written as `<sha>@sha256:<digest>`. Writing only the sha would make a
rebuilt image for the same commit invisible to ArgoCD; the digest lets a re-push
count as a new release.

Exits non-zero when the file does not contain exactly one `image.tag` line, so a
chart refactor fails loudly instead of silently releasing an unchanged tag.
"""

import re
import sys
from pathlib import Path

VALUES = Path("web/deploy/chart/virgo/values-prod.yaml")


def main(argv: list[str]) -> int:
    if len(argv) != 3:
        print(f"usage: {argv[0]} <sha> <digest>", file=sys.stderr)
        return 2
    sha, digest = argv[1], argv[2]
    if not sha or not digest:
        print("✗ sha 与 digest 都不能为空", file=sys.stderr)
        return 2

    if not VALUES.is_file():
        print(f"✗ 找不到 {VALUES}", file=sys.stderr)
        return 1

    text = VALUES.read_text()
    updated, count = re.subn(
        r'(?m)^    tag: ".*"$', f'    tag: "{sha}@{digest}"', text, count=1
    )
    if count != 1:
        print(f"✗ {VALUES} 里没有唯一的 image.tag 行", file=sys.stderr)
        return 1

    if updated == text:
        print(f"· tag 未变化：{sha}@{digest}")
        return 0

    VALUES.write_text(updated)
    print(f"· tag = {sha}@{digest}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
