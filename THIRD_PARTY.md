# 第三方组件与来源

本项目原创代码采用 [Apache License 2.0](LICENSE)，署名见 [NOTICE](docs/NOTICE)。[Cargo.lock](Cargo.lock) 记录 Rust 依赖的确切版本。在仓库根目录运行以下命令查看各包的许可声明和许可文件位置。

```sh
cargo metadata --locked --format-version 1 | jq -r '.packages[] | [.name, .version, .license, .license_file] | @tsv'
```

容器基于 Debian，随附系统证书和[署名文件](docs/NOTICE)。DeepSeek 是外部模型服务，模型权重不随项目分发。请核对服务提供方的数据处理与计费约定，确保有权提交原文和上下文。

依赖清单不包含全部系统组件。再分发前请按目标平台和实际构建产物核对许可证、署名及对应源码要求。
