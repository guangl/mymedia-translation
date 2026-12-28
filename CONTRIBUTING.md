# 参与片屿翻译服务

欢迎修正文档、补充回归用例或改进实现。请遵守[行为准则](CODE_OF_CONDUCT.md)。安全问题请通过[私密报告](SECURITY.md)联系维护者。

## 本地验证

从最新的 `main` 开始，在仓库根目录使用稳定版 Rust。只提交有权公开的合成样例，请勿提交模型密钥、服务令牌、字幕正文、译文和原始模型响应。

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace
```

修改请求字段或错误码时，维护 [Protobuf 契约](src/rpc.proto)，执行 `(cd src && buf build rpc.proto --as-file-descriptor-set -o rpc.bin)` 生成描述文件，随契约一起提交。同步更新 [OpenAPI](docs/openapi.json)、[错误表](src/error/mod.rs)和[进程测试](tests)。用本地模拟模型覆盖初译与校对，测试无需真实模型密钥。运行 `python3 ci/build_site.py` 核对文档与接口。

完整检查见[验证说明](README.md#开发与发布)与[工作流](.github/workflows/ci.yml)。新增行为请更新[场景清单](ci/scenarios.json)并运行 `bash ci/coverage.sh`。

## 提交改动

每个拉取请求聚焦一个改动，说明复现条件、验证命令、结果和未测范围。影响客户端或部署时请更新 [README](README.md) 和[版本记录](CHANGELOG.md)，写明兼容性、迁移与回退办法。
