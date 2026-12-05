#!/usr/bin/env python3
"""Check relative file links in first-party Markdown documentation."""

from pathlib import Path
import re
import subprocess
from urllib.parse import unquote, urlsplit


ROOT = Path(__file__).resolve().parents[1]
LINK = re.compile(
    r"(?:\]\(\s*|^\s*\[[^\]]+\]:\s*)"
    r"(?:<([^>]+)>|([^\s()]+(?:\([^()]*\)[^\s()]*)*))"
)
FENCE = re.compile(r"^ {0,3}(`{3,}|~{3,})(.*)$")
DOCUMENTATION = ("assets", "docs", "scripts", "tests", "web")


def markdown_files():
    files = subprocess.check_output(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
        cwd=ROOT,
    )
    for name in sorted(set(files.decode("utf-8").split("\0"))):
        path = Path(name)
        if path.suffix == ".md" and (len(path.parts) == 1 or path.parts[0] in DOCUMENTATION):
            file = ROOT / path
            if file.is_file():
                yield file


def broken_links(file):
    fence = None
    for number, line in enumerate(file.read_text(encoding="utf-8").splitlines(), 1):
        marker = FENCE.match(line)
        if fence:
            if marker and marker[1].startswith(fence) and not marker[2].strip():
                fence = None
            continue
        if marker:
            fence = marker[1]
            continue
        for match in LINK.finditer(line):
            destination = match[1] or match[2]
            target = urlsplit(destination)
            if target.scheme or target.netloc or not target.path or target.path.startswith("/"):
                continue
            if not (file.parent / unquote(target.path)).exists():
                yield f"{file.relative_to(ROOT)}:{number}: missing target {destination}"


def main():
    files = list(markdown_files())
    problems = [problem for file in files for problem in broken_links(file)]
    for problem in problems:
        print(problem)
    if not problems:
        print(f"Checked relative file links in {len(files)} Markdown files.")
    return bool(problems)


if __name__ == "__main__":
    raise SystemExit(main())
