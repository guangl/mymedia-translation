# 片屿翻译服务更新记录

## 未发布

- 翻译改用 ConnectRPC 一元方法 `mymedia.translation.v1.TranslationService/Translate`，旧翻译路由下线。见 [Protobuf 契约](src/rpc.proto) 和[迁移示例](README.md)。片屿和翻译服务需配套升级或回退，服务根地址和令牌可沿用。

- 统一源码仓库的使用帮助、贡献流程和安全报告入口。

## [v1.0.0](https://github.com/guangl/mymedia-translation/releases/tag/v1.0.0)

- 提供影视资料与字幕的批量翻译、校对、结构化错误及 OpenAPI 文档。
- 提供 Linux AMD64 和 ARM64 镜像及离线归档，正式版同步更新镜像标签与 Git 的 `latest` 分支。
