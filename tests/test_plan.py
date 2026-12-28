"""Keep CI path selection narrow and ensure uncertain changes run every check."""

import unittest

from ci.plan import ALL, select

MAIN = "refs/heads/main"
PR = "refs/pull/17/merge"
RUST_TESTS = {"fmt", "clippy", "tests"}


class Plan(unittest.TestCase):
    def test_manual_site_deploy(self):
        for paths in (None, [], ["src/main.rs"]):
            with self.subTest(paths=paths):
                self.assertEqual(select("workflow_dispatch", MAIN, paths), {"docs", "js"})

    def test_full_verification(self):
        self.assertEqual(ALL, {"fmt", "clippy", "tests", "images", "docs", "js",
                               "release", "gate", "plan"})
        for tag in ("v0.1.0", "v1.0.0-rc.1"):
            with self.subTest(tag=tag):
                self.assertEqual(select("push", f"refs/tags/{tag}", ["docs/style.css"]), ALL)
        for paths in (None, [], ["unknown/path"], [".github/workflows/ci.yml"],
                      ["ci/plan.py"], ["docs/index.html", "unknown/path"]):
            with self.subTest(paths=paths):
                self.assertEqual(select("push", MAIN, paths), ALL)
                self.assertEqual(select("pull_request", PR, paths), ALL)

    def test_single_change(self):
        cases = {
            "README.md": {"docs"},
            "Dockerfile": {"images"},
            ".dockerignore": {"images"},
            "LICENSE": {"images"},
            "docs/index.html": {"docs"},
            "docs/style.css": {"docs"},
            "docs/site.js": {"docs", "js"},
            "docs/NOTICE": {"docs", "images"},
            "docs/openapi.json": {"docs", "tests", "clippy"},
            "src/rpc.proto": RUST_TESTS | {"images", "docs"},
            "src/rpc.bin": RUST_TESTS | {"images"},
            "src/main.rs": RUST_TESTS | {"images"},
            "src/translate/proofread.rs": RUST_TESTS | {"images"},
            "src/error/mod.rs": RUST_TESTS | {"images", "docs"},
            "tests/unit/tests.rs": RUST_TESTS,
            "tests/unit/error/tests.rs": RUST_TESTS,
            "tests/http.rs": RUST_TESTS,
            "ci/build_site.py": {"docs"},
            "ci/image.sh": {"images"},
            "ci/check_coverage.py": {"tests", "gate"},
            "ci/coverage.sh": {"tests"},
            "tests/test_plan.py": {"plan"},
            "tests/test_release.py": {"release"},
            "ci/publish.sh": {"release"},
            "tests/test_coverage.py": {"gate"},
            "ci/scenarios.json": {"docs", "tests"},
        }
        for path, jobs in cases.items():
            with self.subTest(path=path):
                self.assertEqual(select("push", MAIN, [path]), jobs)
                self.assertEqual(select("pull_request", PR, [path]), jobs)

    def test_mixed_changes_schedule_each_job_once(self):
        paths = ["docs/site.js", "docs/style.css", "ci/scenarios.json", "tests/http.rs",
                 "tests/test_coverage.py", "ci/publish.sh", "tests/test_release.py"]
        expected = RUST_TESTS | {"docs", "js", "gate", "release"}
        for changes in (paths, paths[::-1], paths * 2):
            with self.subTest(changes=changes):
                self.assertEqual(select("pull_request", PR, changes), expected)


if __name__ == "__main__":
    unittest.main()
