"""Fails if the documents, the website or the template name another version of
Ripplet than the packages have."""

import re
import subprocess
import sys

version = re.search(r'^version = "(.*)"', open("Cargo.toml").read(), re.M).group(1)
major = version.split(".")[0]
minor = ".".join(version.split(".")[:2])
wrong = []
files = subprocess.run(["git", "ls-files", "*.md", "*.html", "*.liquid", "*.toml"], capture_output=True, text=True, check=True)
for path in files.stdout.split():
    if path.endswith("CHANGELOG.md"):
        continue
    for number, line in enumerate(open(path, encoding="utf-8"), 1):
        # ripplet = "3", ripplet = { version = "3" }, version 3.0, stable (3.x)
        named = re.findall(r'^ripplet[a-z-]* = (?:\{.*version = )?"[~^=]?([\d.]+)"', line)
        named += re.findall(r"stable \((\d+)\.x\)", line)
        if path == "docs/site/index.html":
            named += re.findall(r"version (\d+\.\d+)", line)
        for found in named:
            if found not in (major, minor, version):
                wrong.append(f"{path}:{number}: names {found}, but this is {version}")
print("\n".join(wrong) or f"Every document names {version}.")
sys.exit(bool(wrong))
