# 翻译服务

`mymedia-translation` 提供影视资料和字幕翻译。它接收文本，调用 DeepSeek 初译并逐项校对，按请求顺序返回结果。服务无状态，无需启动片屿、连接数据库或挂载媒体目录。成功的一批会调用模型两次，按模型用量计费。

[在线 API 手册](https://guangl.github.io/mymedia-translation/) · [OpenAPI 3.1](https://guangl.github.io/mymedia-translation/openapi.json) · [错误码和处理建议](ERRORS.md) · [独立发布和回滚](RELEASE.md) · [持续集成](.github/workflows/ci.yml) · [覆盖率与验收场景](COVERAGE.md)

## 单独运行

在翻译进程的环境中设置 `MYMEDIA_DEEPSEEK_API_KEY` 和 `MYMEDIA_TRANSLATION_TOKEN`。前者用于访问模型，后者是调用者使用的独立随机令牌。两者必须使用不同的值，均只含无空白的可打印 ASCII 字符。可用 `MYMEDIA_DEEPSEEK_MODEL` 指定模型，默认 `deepseek-flash`。在仓库根目录运行以下命令。

```sh
cargo run --locked --release
```

默认监听 `127.0.0.1:8788`，可用 `MYMEDIA_BIND` 调整。也可单独构建容器并在本机提供端口。

```sh
docker build -t mymedia-translation .
docker run --rm --read-only -p 127.0.0.1:8788:8788 \
  -e MYMEDIA_DEEPSEEK_API_KEY -e MYMEDIA_DEEPSEEK_MODEL -e MYMEDIA_TRANSLATION_TOKEN \
  mymedia-translation
```

跨主机调用时，请使用可信网络和 HTTPS。避免将密钥、令牌或私密文本写入日志。片屿接入时把 `MYMEDIA_TRANSLATION_URL` 设为服务根地址（例如 `http://127.0.0.1:8788`），让片屿自动追加 `/translate`。在两端设置相同的 `MYMEDIA_TRANSLATION_TOKEN`。

## HTTP 接口

`GET /health` 和 `HEAD /health` 无需鉴权，进程就绪返回 204。此检查不会调用模型或核验额度。

`POST /translate` 接受 JSON。客户端用 `Authorization: Bearer <令牌>` 鉴权。元数据可用 `fields` 指明每段文字的用途。

```sh
curl --fail-with-body http://127.0.0.1:8788/translate \
  -H "Authorization: Bearer $MYMEDIA_TRANSLATION_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"target_language":"zh-CN","fields":["title","summary"],"texts":["Home","She finally returns home."]}'
```

返回示例

```json
{"translations":["归家","她终于回到了家。"],"proofread":true}
```

字幕使用相同的请求地址和鉴权，设置 `subtitle` 为 `true`。可选的 `context.previous` 最多提供三对前文原文和译文，`context.next` 最多提供两条后文原文。上下文只帮助判断语义，不计入返回条数。

```json
{
  "target_language": "zh",
  "subtitle": true,
  "texts": ["<i>Yes.</i>", "Let's go."],
  "context": {
    "previous": [["Ready?", "准备好了吗？"]],
    "next": ["Wait for me!"]
  }
}
```

- `target_language` 必填，使用 2 至 32 个 ASCII 字母、数字或连字符，例如 `zh-CN`、`zh-TW`、`en-GB`。
- `texts` 包含 1 至 24 条非空文本，单条最多 4,000 个字符，合计最多 48,000 字节。整个请求体上限为 100,000 字节。非空 `fields` 必须与 `texts` 等长，每项最多 64 字节。
- 成功返回 200，每项对应一条译文。字幕译文必须是单行，保留原有样式标签与 ASS 控制码，不含时间码箭头。不要在请求中传入视频、文件路径或时间轴。
- 未通过鉴权返回 401。参数越界返回 400，请求体过大返回 413。最多同时处理三批，繁忙时返回 429。模型超时返回 504，其他上游错误、译文不完整或校对失败返回 502。失败时整批不返回初译。
- 元数据初译和校对各限 16 秒，字幕各限 40 秒。客户端应预留网络时间。请求超时后直接重发可能重复计费。

## 出错时

请按 `error.code` 区分原因，向操作者展示 `message` 和 `action`。`stage` 区分请求、初译和校对。能定位到具体条目时，`index` 对应原始 `texts` 的下标，从 0 开始。例如，第二条是空字符串时返回 HTTP 400。

```json
{
  "error": {
    "code": "invalid_text",
    "stage": "request",
    "index": 1,
    "message": "待译文本为空白或含空字符。",
    "action": "移除空白条目和 NUL 字符，同步调整对应的 fields。",
    "retryable": false
  }
}
```

仅在 `retryable` 为 `true` 时考虑自动重试，限制次数，逐步延长等待时间。遇到 `busy` 至少等待响应头 `Retry-After` 指定的秒数。连接超时或中断时，先核对模型用量，再决定是否重发。参阅[完整排错表](ERRORS.md)了解启动失败及所有 HTTP 错误的处理方式。

## 开发和测试

在本仓库使用稳定版 Rust 运行 `cargo test --locked`。测试通过本地模拟模型验证真实 HTTP 请求、鉴权、字幕格式、校对和失败处理，无需真实密钥。生产镜像使用 release 构建，禁用测试模型地址。

- [进程配置和监听](src/main.rs)
- [请求验证、初译与校对](src/translate/mod.rs)
- [DeepSeek 模型请求及响应分类](src/provider/mod.rs)
- [错误码和返回结构](src/error/mod.rs)
- [进程级接口回归](tests/http.rs)


## 维护 API 文档

更新 [OpenAPI](docs/openapi.json)、[页面模板](docs/index.html) 和错误表后，使用 Python 3.11 或更新版本执行 `python3 ci/build_site.py`。打开 `dist/site/index.html` 即可预览。推送到 main 后，[Pages 工作流](.github/workflows/pages.yml)核对接口、版本和错误码，生成并部署静态文档。页面不会连接模型或读取用户的令牌。
