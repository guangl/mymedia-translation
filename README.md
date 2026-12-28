# 片屿翻译服务 · MyMedia Translation

[![持续集成](https://github.com/guangl/mymedia-translation/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/guangl/mymedia-translation/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-2024-934729)](Cargo.toml)
[![Apache 2.0](https://img.shields.io/badge/license-Apache--2.0-2767bc)](LICENSE)
[![正式版](https://img.shields.io/github/v/release/guangl/mymedia-translation)](https://github.com/guangl/mymedia-translation/releases/latest)

为影视资料和字幕提供翻译、校对的独立 Rust ConnectRPC 服务。按顺序提交文本，服务先翻译再逐条校对，按原顺序返回结果。可接入[片屿](https://github.com/guangl/my-media)，也可通过生成的客户端或 cURL 调用。

[快速开始](#快速开始) · [完整文档](https://guangl.github.io/mymedia-translation/) · [OpenAPI 3.1](docs/openapi.json) · [错误码速查](https://guangl.github.io/mymedia-translation/#errors) · [下载](https://github.com/guangl/mymedia-translation/releases)

[版本记录](CHANGELOG.md) · [使用帮助](SUPPORT.md) · [参与贡献](CONTRIBUTING.md) · [安全政策](SECURITY.md) · [第三方声明](THIRD_PARTY.md)

[共享库](core/src/lib.rs)定义请求上限、字幕分批、失败分类和重试条件。调用方自行保存进度和译文。

## 适用场景

- **影视资料**。通过 `fields` 标明片名、简介、集名等用途，让同一批文本采用一致的译名和语气。
- **字幕**。用前文原译对和后文原文帮助判断上下文。服务保留受支持的 HTML 样式与 ASS 控制码，时间轴、文件读写由调用方处理。
- **独立部署**。服务无状态，无需片屿、数据库或媒体目录。初译或校对失败时整批返回错误，调用方可以保留原文。

> **数据与费用**
>
> 服务会把待译文本、字段用途或字幕上下文发送给 DeepSeek，校对时还会发送初译。成功的一批调用模型两次，按模型用量计费。请先确认内容允许发送给模型服务。健康检查不会调用模型。

## 快速开始

### 1. 准备凭据

在 Bash 或 Zsh 中执行。输入 DeepSeek API 密钥时终端不会回显。以下命令为本次试用生成独立的调用令牌，请在同一个终端继续操作。

```sh
printf 'DeepSeek API key: '
read -r -s MYMEDIA_DEEPSEEK_API_KEY
printf '\n'
export MYMEDIA_DEEPSEEK_API_KEY
export MYMEDIA_TRANSLATION_TOKEN="$(openssl rand -hex 32)"
```

长期部署请在密钥管理工具中保存令牌并注入两端。重新生成令牌后，记得同步更新客户端并重启相关进程。

| 环境变量 | 必填 | 说明 |
| --- | --- | --- |
| `MYMEDIA_DEEPSEEK_API_KEY` | 是 | 模型提供方签发的密钥，仅交给翻译服务 |
| `MYMEDIA_TRANSLATION_TOKEN` | 是 | 客户端请求携带的 Bearer 令牌，必须与模型密钥不同 |
| `MYMEDIA_DEEPSEEK_MODEL` | 否 | 默认 `deepseek-flash` |
| `MYMEDIA_BIND` | 否 | 本地进程默认 `127.0.0.1:8788`，容器内默认 `0.0.0.0:8788` |

两项凭据都须为不含空白的可打印 ASCII 字符。不要把密钥、令牌或私密文本提交到仓库。跨主机调用请使用 HTTPS。

### 2. 启动服务

**Docker** 提供 Linux AMD64 和 ARM64 镜像。下面的命令拉取 [GitHub Packages](https://github.com/guangl/mymedia-translation/pkgs/container/mymedia-translation) 的最新正式版，仅将端口映射到宿主机回环地址。使用前请确认镜像实现了本版的 ConnectRPC 契约。若正式版尚未支持，请从当前源码构建。

```sh
docker run -d --pull always --name mymedia-translation \
  --read-only --cap-drop ALL --stop-timeout 90 \
  -p 127.0.0.1:8788:8788 \
  -e MYMEDIA_DEEPSEEK_API_KEY \
  -e MYMEDIA_TRANSLATION_TOKEN \
  -e MYMEDIA_DEEPSEEK_MODEL \
  ghcr.io/guangl/mymedia-translation:latest
```

无法访问 GHCR 时，可从 [v1.0.0 Release](https://github.com/guangl/mymedia-translation/releases/tag/v1.0.0) 下载对应架构的 `.tar.gz`，按[离线部署步骤](https://guangl.github.io/mymedia-translation/#rollback)核对 GitHub 提供的摘要并载入镜像。离线运行时去掉 `--pull always`，将上面最后一行替换为 `mymedia-translation:v1.0.0`。

**从源码运行**。安装稳定版 Rust，在本仓库根目录执行以下命令。若已启动容器，请先释放同一端口。源码启动会占用前台终端，调用时需在另一个终端提供相同的访问令牌。

```sh
cargo run --locked --release
```

### 3. 确认进程就绪

```sh
curl -i http://127.0.0.1:8788/health
```

预期返回 `204 No Content`。若无法连接，先用 `docker logs mymedia-translation` 查看启动错误，再检查端口和网络。健康检查成功只说明进程可达，模型权限和额度需通过翻译请求确认。

## 调用接口

| 方法和路径 | 鉴权 | 成功结果 |
| --- | --- | --- |
| [`GET /health`](https://guangl.github.io/mymedia-translation/#health) | 无 | 204，无正文 |
| [`HEAD /health`](https://guangl.github.io/mymedia-translation/#head) | 无 | 204，仅响应头 |
| [`POST /mymedia.translation.v1.TranslationService/Translate`](https://guangl.github.io/mymedia-translation/#translate) | Bearer | 200，译文数组和校对标记 |

[Protobuf 契约](src/rpc.proto) 定义了服务的唯一业务方法。片屿使用 Connect 一元 RPC 和二进制 Protobuf（`application/proto`）。下例用同一方法的 Protobuf JSON 映射调试。升级时请同步更新调用方和翻译服务。

### 翻译片名和简介

```sh
curl --fail-with-body -sS http://127.0.0.1:8788/mymedia.translation.v1.TranslationService/Translate \
  -H "Authorization: Bearer $MYMEDIA_TRANSLATION_TOKEN" \
  -H 'Connect-Protocol-Version: 1' \
  -H 'Content-Type: application/json' \
  -d '{"targetLanguage":"zh-CN","texts":["Home","She finally returns home."],"fields":["title","summary"]}'
```

示例响应如下。`translations[i]` 对应 `texts[i]`，具体译法可能随模型输出变化。

```json
{
  "translations": ["归家", "她终于回到了家。"],
  "proofread": true
}
```

### 翻译字幕

使用相同的地址和请求头，提交以下 JSON。`previous` 最多包含三对前文原文与译文，`next` 最多包含两条后文原文。两者只供参考，返回结果只包含 `texts` 中的两条字幕。

```json
{
  "targetLanguage": "zh",
  "subtitle": true,
  "texts": ["<i>Yes.</i>", "Let's go."],
  "context": {
    "previous": [{"original": "Ready?", "translation": "准备好了吗？"}],
    "next": ["Wait for me!"]
  }
}
```

每批 1 至 24 条，每条最多 4,000 个字符，原文合计最多 48,000 字节，整个请求体最多 100,000 字节。每个进程最多同时处理三批。初译和校对每轮时限为元数据 16 秒、字幕 40 秒，客户端请为两轮及网络传输留出时间。更多示例见 [cURL 和 Python 调用指南](https://guangl.github.io/mymedia-translation/#examples)。

## 接入 MyMedia

支持独立翻译服务的片屿版本读取以下两个环境变量。服务地址填写根地址，片屿会自动追加 `/mymedia.translation.v1.TranslationService/Translate`。

| 片屿配置 | 填写方式 |
| --- | --- |
| `MYMEDIA_TRANSLATION_URL` | 同一主机直接运行时填 `http://127.0.0.1:8788`。在片屿 Compose 的同一网络中填 `http://translation:8788` |
| `MYMEDIA_TRANSLATION_TOKEN` | 与翻译服务端保持一致。片屿仅调用翻译时无需持有模型密钥 |

如果翻译服务已在运行，配置好以上两项后重启片屿即可。容器内的 `127.0.0.1` 指向容器自身，请从片屿所在的网络确认服务可达。

片屿的 `translation` Compose 配置从锁定的翻译子模块构建镜像。将上面两项写入 `deploy/.env`，服务地址使用 `http://translation:8788`，另设 `MYMEDIA_TRANSLATION_DEEPSEEK_API_KEY`。Compose 会将它映射为翻译容器的 `MYMEDIA_DEEPSEEK_API_KEY`。在 **MyMedia 仓库根目录** 执行以下命令。

```sh
git submodule update --init -- server/translation
docker compose --env-file deploy/.env -f deploy/compose.yaml --profile translation up -d --build
```

直接接入已经部署的兼容服务时，可省略翻译子模块和 `--profile translation`。

## 出错时如何处理

Connect 错误的 `message` 提供说明及处理建议。将 `details` 中类型为 `mymedia.translation.v1.TranslationFailure` 的 `value` 按无填充 Base64 解码，再解析为 [TranslationFailure](src/rpc.proto)。`stage` 标明请求校验、初译或校对阶段，`code` 标明下表中的具体原因，`index` 为可选的原文下标，从 0 开始。协议层拒绝可能没有业务详情。

| 常见错误 | 处理方法 |
| --- | --- |
| `401 unauthorized` | 核对客户端令牌和服务端 `MYMEDIA_TRANSLATION_TOKEN`，确认代理保留了 Authorization 请求头 |
| `429 busy` | 减少并发，至少等待 `Retry-After` 指定的秒数 |
| `502 provider_auth` | 在翻译服务中核对模型密钥和账号权限 |
| `502 provider_quota` | 检查模型账号余额和额度，恢复后重试 |
| `504 provider_timeout` | 先确认模型用量和网络状态，避免重复计费 |

调用方只需提交目标语言和原文。可传 `{"targetLanguage":"zh-CN","texts":["Hello"],"retries":2}`。初译和校对共享 `retries` 次额外请求，省略时为 1，设为 0 时不重试。临时连接失败或收到不带 Retry-After 的 503 时，从 250 毫秒开始延长等待，每次最多等 4 秒，维持各阶段原有的超时。校对重试沿用初译。超时、响应中断、鉴权失败和限流不会触发服务内部重发。调用方负责字段选择、译文复用和保存，收到上游不可用或限流错误时应避免立即重复提交整批。参阅[完整错误表](https://guangl.github.io/mymedia-translation/#errors)和[启动排错](https://guangl.github.io/mymedia-translation/#troubleshooting)。

## 开发与发布

在仓库根目录运行 `cargo test --locked`。测试使用本地模拟模型，无需真实密钥。要复现 CI 的覆盖率检查，按[覆盖率指南](https://guangl.github.io/mymedia-translation/#coverage)安装工具后直接执行 `bash ci/coverage.sh`，无需再单独跑测试。

| 目录 | 职责 |
| --- | --- |
| [`src/main.rs`](src/main.rs) | 配置、监听与优雅退出 |
| [`src/translate/`](src/translate/) | 请求校验、翻译与校对 |
| [`src/provider/`](src/provider/) | 模型调用和上游错误分类 |
| [`src/error/`](src/error/) | 错误码、处理建议与 Connect 错误详情 |
| [`tests/`](tests/) | [单元测试](tests/unit/)、真实进程的 ConnectRPC 回归和 CI 脚本测试 |
| [`docs/`](docs/) 和 [`ci/`](ci/) | OpenAPI、Pages、验收场景与构建发布脚本 |

[CI](https://github.com/guangl/mymedia-translation/actions/workflows/ci.yml) 按改动选择任务。版本标签 `v<版本号>` 必须匹配 `Cargo.toml`，全部检查通过后发布 GitHub Release 和 GitHub Packages 多架构镜像。正式版会同步更新镜像的 `latest` 标签和 Git 的 `latest` 分支，候选版只使用版本标签。详细流程见[发布与回滚](https://guangl.github.io/mymedia-translation/#release)。

本项目采用 [Apache License 2.0](LICENSE)。[署名声明](https://guangl.github.io/mymedia-translation/#notice)与镜像随附的 NOTICE 保持一致。
