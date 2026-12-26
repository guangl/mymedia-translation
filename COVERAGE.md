# 覆盖率和场景清单

CI 对 Linux 上的翻译服务分别检查可执行行、函数、分支和场景，四项均须 100%。按整数判断已命中数与总数是否相同。没有分支数据、遗漏生产文件、场景缺失或用例失败都会阻止发布。

## 本地复现

在 Linux 或 macOS 仓库根目录执行以下命令。镜像和常规测试使用稳定版 Rust，分支插桩单独使用固定的 Nightly。模型与网络错误均由本地测试模拟。

```sh
rustup toolchain install nightly-2026-12-20 --profile minimal --component llvm-tools-preview
cargo install cargo-llvm-cov --locked --version 0.8.7
python3 ci/test_coverage.py
bash ci/coverage.sh
```

[检查脚本](ci/check_coverage.py)核对 `src/` 中服务代码的 LLVM 报告，排除测试文件 `tests.rs` 和独立的 `tests/` 测试程序。分支统计使用 LLVM 在该平台插桩的真假出口。CI 脚本另有门禁和发布测试。原始报告与测试日志分别保存在 `coverage/llvm.json`、`coverage/tests.log`。

## 验收范围

每个[已记录错误码](ERRORS.md)对应一个独立场景，验证 HTTP 状态、JSON 错误结构、阶段、处理建议、重试策略和适用的下标。对照下表再核验正常路径、边界和故障。两部分共同构成分母。分子只统计本次测试实际通过的用例，或在断言成功后输出的 `SCENARIO` 标记。新增接口或行为时，同步添加清单条目及断言。100% 表示清单全部通过，不能保证覆盖所有可能的输入或模型行为。

| 用例或标记 | 验证内容 |
| --- | --- |
| `reports_version_and_rejects_unsupported_options_before_startup` | 版本查询与非法命令行参数 |
| `startup_identifies_the_missing_setting_without_printing_credentials` | 缺少模型密钥或调用令牌，进程退出且不打印凭据 |
| `tests::defaults_to_loopback_and_trims_configured_model` | 默认监听回环地址，模型可配置 |
| `tests::rejects_invalid_or_reused_credentials_without_disclosing_them` | 无效凭据与重复使用凭据 |
| `tests::reports_client_and_listener_failures_with_recovery_steps` | 客户端初始化、端口占用、权限和服务异常 |
| `tests::interrupt_stops_service_even_if_termination_signal_registration_fails` | 终止信号注册失败时仍可中断 |
| `shutdown.sigterm` | 进程收到 SIGTERM 后正常退出 |
| `http.health` | GET 和 HEAD 健康检查均返回 204 |
| `http.reject_before_model` | 路由、鉴权、内容类型、JSON 和请求体限制，失败时不调用模型 |
| `http.two_pass_subtitles` | 真实 HTTP 初译和校对，保留原译或替换并按原文排序 |
| `http.fail_closed` | 上游鉴权和校对失败时不返回部分译文 |
| `http.private_logs` | 日志不包含令牌、模型密钥、对话或上游原文 |
| `translate::tests::accepts_input_limits_in_their_documented_units` | 字符、字节、条数和字段上限 |
| `translate::tests::checks_both_sides_of_subtitle_context` | 前文原译对和后文格式与数量限制 |
| `translate::tests::preserves_cue_order_and_rejects_missing_or_unsafe_lines` | 缺项、乱序、空行、换行、时间码与非法值 |
| `translate::tests::limits_metadata_by_character_and_subtitles_by_utf8_byte_in_both_passes` | 两轮均执行元数据字符和字幕字节限制 |
| `translate::tests::preserves_html_and_ass_markup_in_order` | HTML、ASS 标记和相对顺序 |
| `translate::tests::validates_batches_before_reserving_translation_capacity` | 先校验再限流，元数据与字幕成功或失败时均归还容量 |
| `translate::tests::requires_one_safe_proofreading_decision_per_original` | 校对必须逐条接受或给出合规修订 |
| `provider::tests::classifies_http_failures_without_forwarding_provider_messages` | 上游状态分类和信息隔离 |
| `provider::tests::never_accepts_partial_or_filtered_text_as_a_completion` | 空结果、截断、过滤和异常结束原因 |
| `provider::tests::isolates_invalid_model_and_request_timeout` | 模型不可用与请求超时 |
| `provider::tests::empty_selection_uses_the_default_model` | 默认和指定模型 |
| `provider::tests::distinguishes_invalid_headers_from_an_unreachable_provider` | 非法鉴权头与连接失败 |
| `provider::tests::rejects_broken_or_oversized_responses_and_stalled_bodies` | 响应断流、卡住和大小边界 |
| `provider::tests::preserves_status_when_an_error_body_is_missing_or_invalid` | 错误正文损坏时按状态码处理 |
