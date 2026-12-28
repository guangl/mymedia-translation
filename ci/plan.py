"""Route each change to its consumers. A version tag always verifies the full tree."""

import os
import re
import subprocess
from pathlib import Path

ALL = {"fmt", "clippy", "tests", "images", "docs", "js", "release", "gate", "plan"}
RUST = {"fmt", "clippy", "tests"}
INPUTS = {
    "src/rpc.proto": RUST | {"images", "docs"},
    "src/rpc.bin": RUST | {"images"},
    "README.md": {"docs"},
    "docs/index.html": {"docs"},
    "docs/style.css": {"docs"},
    "docs/site.js": {"docs", "js"},
    "docs/NOTICE": {"docs", "images"},
    "docs/openapi.json": {"docs", "tests", "clippy"},
    "Dockerfile": {"images"},
    ".dockerignore": {"images"},
    "LICENSE": {"images"},
    "ci/build_site.py": {"docs"},
    "ci/check_coverage.py": {"tests", "gate"},
    "ci/coverage.sh": {"tests"},
    "ci/scenarios.json": {"docs", "tests"},
    "ci/image.sh": {"images"},
    "ci/publish.sh": {"release"},
    "tests/test_release.py": {"release"},
    "tests/test_coverage.py": {"gate"},
    "tests/test_plan.py": {"plan"},
}


def affected(path):
    if path.endswith(".rs"):
        if path.startswith("tests/"):
            return RUST
        if path.startswith("src/"):
            return RUST | {"images"} | ({"docs"} if path == "src/error/mod.rs" else set())
    return INPUTS.get(path, ALL)


def select(event, ref, paths):
    if event == "workflow_dispatch":
        return {"docs", "js"}
    if not paths or ref.startswith("refs/tags/"):
        return ALL
    return set().union(*(affected(path) for path in paths))


def changes(base):
    if not re.fullmatch(r"[0-9a-f]{40}(?:[0-9a-f]{24})?", base) or not base.strip("0"):
        return None
    # On PRs HEAD is the tested merge commit. Compare with the base tree.
    # Both names of a move matter, including moving production code into tests.
    try:
        diff = subprocess.check_output([
            "git", "diff", "--no-renames", "--name-only", "-z", base, "HEAD", "--"
        ])
    except subprocess.CalledProcessError:
        print("无法读取基准提交，本次运行所有检查。")
        return None
    return [os.fsdecode(path) for path in diff.split(b"\0") if path]


if __name__ == "__main__":
    event, ref = os.environ["GITHUB_EVENT_NAME"], os.environ["GITHUB_REF"]
    paths = changes(os.environ.get("BASE", "")) if not ref.startswith("refs/tags/") else None
    enabled = select(event, ref, paths)
    print("本次运行", ", ".join(sorted(enabled)))
    with Path(os.environ["GITHUB_OUTPUT"]).open("a") as output:
        for job in sorted(ALL):
            print(f"{job}={str(job in enabled).lower()}", file=output)
