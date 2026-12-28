"""Build an offline-readable API reference from the versioned API and error catalog."""

import json
import re
import shutil
import tomllib
from html import escape
from http import HTTPStatus
from pathlib import Path
from pprint import pformat

ROOT = Path(__file__).resolve().parents[1]
DOCS = ROOT / "docs"
SITE = ROOT / "dist/site"


def example(operation, key):
    return operation["content"]["application/json"]["examples"][key]["value"]


def block(label, source):
    return (f'<div class="snippet"><div class="bar">{escape(label)}'
            '<button class="copy" type="button">复制</button></div>'
            f'<pre tabindex="0"><code>{escape(source)}</code></pre></div>')


def sample(post, mode, language):
    data = example(post["requestBody"], mode)
    body = json.dumps(data, ensure_ascii=False, indent=2)
    if language == "curl":
        # A quoted heredoc also handles dialogue containing single quotes and '$'.
        return block("cURL", """curl --fail-with-body -sS http://127.0.0.1:8788/mymedia.translation.v1.TranslationService/Translate \\
  -H "Authorization: Bearer $MYMEDIA_TRANSLATION_TOKEN" \\
  -H 'Connect-Protocol-Version: 1' \\
  -H 'Content-Type: application/json' \\
  --data-binary @- <<'JSON'
""" + body + "\nJSON")
    return block("Python 3 · 标准库", '''import json
import os
from urllib.error import HTTPError
from urllib.request import Request, urlopen

payload = ''' + pformat(data, width=68, sort_dicts=False) + '''
data = json.dumps(payload, ensure_ascii=False)
req = Request("http://127.0.0.1:8788/mymedia.translation.v1.TranslationService/Translate", data.encode(), {
    "Authorization": "Bearer " + os.environ["MYMEDIA_TRANSLATION_TOKEN"],
    "Connect-Protocol-Version": "1",
    "Content-Type": "application/json",
})
try:
    with urlopen(req, timeout=90) as response:
        print(json.load(response)["translations"])
except HTTPError as error:
    problem = json.load(error)
    print(problem["code"], problem.get("message"))''')


def catalog(api):
    rows = []
    codes = {}
    # The runtime catalog owns the wording. Fail closed if its syntax changes
    # and any documented status or identifier can no longer be extracted.
    source = (ROOT / "src/error/mod.rs").read_text().split("catalog! {", 1)[1]
    entry = re.compile(
        r'^\s*([A-Z]\w*),\s*([A-Z_]+),\s*(true|false),\s*'
        r'("(?:[^"\\]|\\.)*"),\s*("(?:[^"\\]|\\.)*");', re.M)
    for variant, status_name, flag, problem, fix in entry.findall(source):
        name = re.sub(r"(?<!^)(?=[A-Z])", "_", variant).lower()
        status = "413" if status_name == "PAYLOAD_TOO_LARGE" else str(HTTPStatus[status_name].value)
        retry = "是" if flag == "true" else "否"
        message, action = json.loads(problem), json.loads(fix)
        codes[name] = status
        rows.append(f'<article class="issue" id="{name}" data-retry="{retry}">'
                    f'<div><b>{status}</b><code>{name}</code>'
                    f'<small>{"可有限重试" if retry == "是" else "停止自动重试"}</small></div>'
                    f'<strong>{escape(message)}</strong><p>{escape(action)}</p></article>')
    statuses = dict(api["paths"]["/mymedia.translation.v1.TranslationService/Translate"]["post"]["responses"])
    declared = {code: status for status, response in statuses.items()
                for code in response.get("x-error-codes", [])}
    if (not codes or len(codes) != len(rows) or codes != declared
            or set(codes) != set(api["components"]["schemas"]["Error"]["properties"]["code"]["enum"])):
        raise ValueError("请检查 OpenAPI、错误表和各响应的错误码与 HTTP 状态是否一致。")
    return "".join(rows), len(rows)


def main():
    api = json.loads((DOCS / "openapi.json").read_text())
    paths = api["paths"]
    methods = {(verb, path) for path in paths for verb in paths[path]}
    if methods != {("get", "/health"), ("head", "/health"), ("post", "/mymedia.translation.v1.TranslationService/Translate")}:
        raise ValueError("请在 API 页面上同步新路径和方法。")
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
    if api["info"]["version"] != version:
        raise ValueError("请把 docs/openapi.json 的 info.version 更新到 Cargo.toml 的版本。")
    post = paths["/mymedia.translation.v1.TranslationService/Translate"]["post"]
    issues, count = catalog(api)
    parts = {"errors": issues, "count": str(count), "version": escape(version)}
    cases = json.loads((ROOT / "ci/scenarios.json").read_text())
    parts["scenario_count"] = str(count + len(cases))
    parts["cases"] = "".join(
        f'<li>{escape(case["description"])}<code>{escape(case["id"])}</code></li>'
        for case in cases
    )
    for mode in ["metadata", "subtitle"]:
        for lang in ["curl", "python"]:
            parts[mode + "_" + lang] = sample(post, mode, lang)
        parts[mode + "_reply"] = block("200 OK", json.dumps(example(post["responses"]["200"], mode),
                                                            ensure_ascii=False, indent=2))
    parts["error_example"] = block("400 Bad Request", json.dumps(
        example(post["responses"]["400"], "invalid_text"), ensure_ascii=False, indent=2))
    parts["notice"] = escape((DOCS / "NOTICE").read_text().strip())
    parts["health"] = block("cURL", "curl -i http://127.0.0.1:8788/health")
    for key in ("TranslateRequest", "SubtitleContext", "TranslateResponse", "Error"):
        schema = api["components"]["schemas"][key]
        fields = [f'<div><dt><code>{escape(name)}</code>'
                  + ('<em>必填</em>' if name in schema.get("required", []) and key == "TranslateRequest" else '')
                  + f'</dt><dd>{escape(data["description"])}</dd></div>'
                  for name, data in schema["properties"].items()]
        parts[key] = "".join(fields)
    html = re.sub(r"@@(\w+)@@", lambda m: parts[m[1]], (DOCS / "index.html").read_text())
    if set(re.findall(r'href="#([^"]+)"', html)) - set(re.findall(r'id="([^"]+)"', html)):
        raise ValueError("页面有无法跳转的锚点，请核对目录和章节编号。")
    SITE.mkdir(exist_ok=True, parents=True)
    for file in ("style.css", "site.js", "openapi.json", "NOTICE"):
        shutil.copyfile(DOCS / file, SITE / file)
    shutil.copyfile(ROOT / "src/rpc.proto", SITE / "rpc.proto")
    (SITE / "index.html").write_text(html)
    print(f"API {version} · {len(methods)} 种调用 · {count} 种错误")


if __name__ == "__main__":
    main()
