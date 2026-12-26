# 翻译服务的独立版本

版本由本仓库的 `Cargo.toml` 决定，构建、测试和发布均无需检出 MyMedia。只在推送匹配版本的 `v` 标签时发布。推送到 `main` 和提交拉取请求会运行验证，不会发布镜像或创建 Release。

## 发布前检查

1. 在 `Cargo.toml` 和 `docs/openapi.json` 的 `info.version` 同步更新版本，执行 `cargo check` 并核对 `Cargo.lock` 的差异。使用 `0.1.0` 或 `0.2.0-rc.1` 这样的版本。不要带 `+build` 后缀。候选版本会标记为预发布。
2. 在仓库根目录运行以下检查。需要稳定版 Rust、Bash、Python 3、jq、sha256sum 和 Docker。发布脚本测试在临时目录内模拟 Git、Docker 和 GitHub，不需要凭据。

```sh
bash ci/version.sh
python3 ci/test_release.py
python3 ci/test_coverage.py
python3 ci/build_site.py
bash ci/coverage.sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
bash ci/image.sh amd64
```

最后一步按 Docker 引擎架构选择 `amd64` 或 `arm64`。它在本机随机回环端口运行只读容器，验证健康检查和缺少令牌时的错误说明。测试使用占位密钥。

3. 提交版本文件和对应改动，确认待发布提交通过检查。发布时在该提交上创建新标签并推送。以下命令会触发正式发布。

```sh
version=$(bash ci/version.sh) || exit 1
git tag -a "v$version" -m "MyMedia Translation $version"
git push origin "refs/tags/v$version"
```

## CI 做了什么

[工作流](.github/workflows/ci.yml)先验证版本、代码和测试，再分别在两个原生 Linux 运行器构建并验证镜像。发布还需要通过[覆盖率检查](COVERAGE.md)，行、函数、分支和清单场景都须达到 100%。覆盖率工具的安装方法见该文档。发版任务从本次运行下载两个镜像，重新核对标签提交、文件摘要、镜像架构、版本和提交标记。所有核对通过后才创建 Release 草稿。上传 GHCR 并确认一个版本标签同时包含 AMD64、ARM64 后才公开草稿。不会重建镜像或更新 `latest` 镜像标签。

仅发布任务需要 `contents: write` 和 `packages: write`。使用 Actions 提供的令牌，无需配置模型密钥或个人令牌。首次发布前，请确认仓库允许这两项权限，并限制版本标签的创建者。已有同名 GHCR 包时，应为该仓库授予包的 Actions 写入权限。

## 部署和回滚

- 在线部署使用 `ghcr.io/<小写所有者>/<小写仓库名>:v0.1.0`。按需将示例版本替换为 Release 标签。私有包需要先登录 GHCR。
- 离线部署从同一个 Release 下载目标架构的 `.tar.gz` 和对应的 `.sha256` 文件。以 AMD64 为例，在下载目录执行以下命令。

```sh
archive=mymedia-translation-0.1.0-linux-amd64.tar.gz
sha256sum -c "$archive.sha256" && docker load -i "$archive"
```

本地镜像名为 `mymedia-translation:v0.1.0`。按 [README](README.md) 设置运行参数并验证 `GET /health`。要回滚，使用上一个已验证的镜像标签重建容器。新版本不会自动移动 MyMedia 固定的子模块提交。

## 失败时如何处理

| 现象 | 处理 |
| --- | --- |
| 标签、清单版本或提交不一致 | 检查标签指向和 `Cargo.toml`，确认锁文件已提交。已发布版本有误时递增版本，不要移动原标签。 |
| 格式、静态检查或用例未通过 | 按失败步骤在本机复现。用 `cargo fmt --all` 修正格式，处理首个编译或测试错误后重新检查。 |
| ARM64 任务排队或镜像架构不符 | 检查仓库可用的 ARM64 Linux 运行器，必要时更换对应的 runner 标签，保留两个架构的测试。 |
| 镜像附件过期、缺失或 SHA-256 不一致 | 不要加载或发布该文件。重新运行该标签的完整工作流，避免拼接不同运行的附件。 |
| 草稿创建失败 | 检查远端标签、已有同版本 Release 和仓库写权限。已公开的版本不可覆盖。 |
| GHCR 登录、上传或多架构清单校验失败 | 检查包授权、网络和两个架构的上传日志。部分架构标签可能已经可见。核实没有已公开的同版本 Release 后，只删除本次失败的草稿、保留 Git 标签，再重新运行工作流。 |
| 最后一步公开草稿失败 | 确认相同标签的两个归档、校验文件及 GHCR 多架构清单均已验证。恢复权限后可在 GitHub 发布该草稿。 |
