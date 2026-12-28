"""Exercise the coverage gate with synthetic LLVM reports and test logs."""

import io
import json
import os
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest.mock import patch

from ci.check_coverage import measure, scenarios, verify

LOG = "test translate::success ... ok\nSCENARIO error.busy\n"


class CoverageGate(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory())).resolve()
        self.enterContext(patch.dict(os.environ, GITHUB_STEP_SUMMARY=""))
        self.enterContext(redirect_stdout(io.StringIO()))
        source = self.root / "src/main.rs"
        source.parent.mkdir()
        source.touch()
        (self.root / "tests/unit").mkdir(parents=True)
        (self.root / "tests/unit/tests.rs").touch()
        (self.root / "ci").mkdir()
        (self.root / "docs").mkdir()
        self.catalog()
        self.summary = {
            key: {"covered": n, "count": n, "percent": 100}
            for key, n in (("lines", 4), ("functions", 1), ("branches", 2))
        }
        self.report = {"files": [{"filename": str(source), "summary": self.summary,
                                  "branches": [[1, 4, 1, 8, 1, 1]]}]}

    def test_complete(self):
        metrics = measure(self.root, self.report)
        metrics["scenarios"] = scenarios(self.root, LOG)
        self.assertEqual(metrics, {"lines": [4, 4], "functions": [1, 1],
                                   "branches": [2, 2], "scenarios": [2, 2]})
        verify(metrics)

    def test_uninstrumented_source(self):
        (self.root / "src/new.rs").touch()
        with self.assertRaises(ValueError):
            measure(self.root, self.report)

    def test_no_branch_instrumentation(self):
        self.report["files"][0]["branches"] = []
        self.summary["branches"].update(covered=0, count=0)
        with self.assertRaises(ValueError):
            verify(measure(self.root, self.report))

    def test_rounded_percentage_is_not_complete(self):
        for name, metric in self.summary.items():
            with self.subTest(name=name), patch.dict(metric, covered=9999999, count=10000000):
                with self.assertRaises(ValueError):
                    verify(measure(self.root, self.report))

    def test_each_scenario_must_pass(self):
        for log in (LOG.splitlines()[0], LOG.replace("ok", "ignored"), LOG.splitlines()[1]):
            with self.subTest(log=log):
                hits = scenarios(self.root, log)
                self.assertEqual(hits, [1, 2])
                with self.assertRaises(ValueError):
                    verify({"scenarios": hits})

    def catalog(self, workflows=1, codes=1):
        cases = [{"id": "translate::success"}] * workflows
        error = {"properties": {"code": {"enum": ["busy"] * codes}}}
        api = {"components": {"schemas": {"Error": error}}}
        (self.root / "ci/scenarios.json").write_text(json.dumps(cases))
        (self.root / "docs/openapi.json").write_text(json.dumps(api))

    def test_duplicate_or_empty_catalog(self):
        for workflows, codes in ((0, 1), (2, 1), (1, 0), (1, 2)):
            with self.subTest(workflows=workflows, codes=codes):
                self.catalog(workflows, codes)
                with self.assertRaises(ValueError):
                    scenarios(self.root, LOG)


if __name__ == "__main__":
    unittest.main()
