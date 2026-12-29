"""Extracts a version's section from CHANGELOG.md for a GitHub release.

    release_notes.py VERSION
"""

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent.parent
HEADING_RE = re.compile(r"^## \[?([^\s\]]+)\]?(?:\s|$)")
LINK_REF_RE = re.compile(r"^\[[^\]]+\]:\s")
FENCE_RE = re.compile(r"^\s*(`{3,}|~{3,})")


def notes(version):
    found = []
    inside = False
    in_fence = False
    for line in (ROOT / "CHANGELOG.md").read_text(encoding="utf-8").splitlines():
        if FENCE_RE.match(line):
            in_fence = not in_fence
        if not in_fence:
            heading = HEADING_RE.match(line)
            if heading:
                if inside:
                    break
                inside = heading.group(1) == version
                continue
        if inside:
            if not in_fence and LINK_REF_RE.match(line):
                continue
            found.append(line)
    text = "\n".join(found).strip()
    if not text:
        sys.exit(f"CHANGELOG.md has no section for {version}")
    return text


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__.strip())
    print(notes(sys.argv[1]))
