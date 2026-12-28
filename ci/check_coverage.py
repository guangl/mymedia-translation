"""Reject incomplete LLVM data and unverified scenarios, including new API errors."""

import json
import os
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
METRICS = {"lines": "行", "functions": "函数", "branches": "分支"}


def measure(root, report):
    sources = {p.resolve() for base in ("src", "core/src") for p in (root / base).rglob("*.rs")}
    files = {Path(f["filename"]).resolve(): f for f in report["files"]}
    missing = sources - files.keys()
    if not sources or missing:
        raise ValueError(f"LLVM 报告缺少生产源码，请核对模块注册和插桩配置。{sorted(missing)}")
    totals = {name: [0, 0] for name in METRICS}
    for path in sorted(sources):
        unit = files[path]
        for name, title in METRICS.items():
            metric = unit["summary"][name]
            hit, count = metric["covered"], metric["count"]
            if not (0 <= hit <= count) or (name != "branches" and count == 0):
                raise ValueError(f"{path} 的{title}覆盖数据无效，请检查 LLVM 版本和源码清单。")
            totals[name][0] += hit
            totals[name][1] += count
            if hit != count:
                print(f"{path.relative_to(root)} 的{title}覆盖不足，命中 {hit}/{count}。请补充回归测试。")
        # Multiple binaries or generic instantiations can exercise opposite
        # outcomes at the same source location. LLVM's file summary is authoritative.
        metric = unit["summary"]["branches"]
        outcomes = {}
        for line, column, _, _, yes, no, *_ in unit["branches"]:
            pair = outcomes.setdefault((line, column), [0, 0])
            pair[0] += yes
            pair[1] += no
        for (line, column), (yes, no) in outcomes.items():
            if 0 in (yes, no) and metric["covered"] != metric["count"]:
                print(f"{path.relative_to(root)}:{line}:{column} 分支次数 true={yes}, false={no}")
    return totals


def scenarios(root, log):
    cases = [item["id"] for item in json.loads((root / "ci/scenarios.json").read_text())]
    api = json.loads((root / "docs/openapi.json").read_text())
    errors = api["components"]["schemas"]["Error"]["properties"]["code"]["enum"]
    expected = cases + [f"error.{name}" for name in errors]
    if not cases or not errors or len(expected) != len(set(expected)):
        raise ValueError("场景或错误清单为空或有重复项，请检查 ci/scenarios.json 和 docs/openapi.json。")
    passed = set(re.findall(r"^test ([\w:]+) \.\.\. ok$", log, re.M))
    passed.update(re.findall(r"^SCENARIO ([\w.]+)$", log, re.M))
    missing = set(expected) - passed
    if missing:
        print(f"未验证场景 {sorted(missing)}。请补充断言并确认用例已执行。")
    return [len(expected) - len(missing), len(expected)]


def verify(metrics):
    ok = True
    for name, (hit, count) in metrics.items():
        complete = count > 0 and hit == count
        # Never use rounded percentages for the gate or label a partial result as 100%.
        label = "100%" if complete else "未达 100%"
        line = f"{METRICS.get(name, '场景')}覆盖率 {hit}/{count}（{label}）"
        print(line)
        if summary := os.getenv("GITHUB_STEP_SUMMARY"):
            with Path(summary).open("a") as output:
                print(f"- {line}", file=output)
        ok &= complete
    if not ok:
        raise ValueError("覆盖率不足或分母为零。请检查分支插桩、缺失场景和未执行的源代码。")


def main():
    directory = ROOT / "coverage"
    report, = json.loads((directory / "llvm.json").read_text())["data"]
    metrics = measure(ROOT, report)
    metrics["scenarios"] = scenarios(ROOT, (directory / "tests.log").read_text())
    verify(metrics)


if __name__ == "__main__":
    main()
