//! Limits and safe retry decisions shared by the translation service and its clients.
use std::time::Duration;

pub const TEXT_LIMIT: usize = 4000;
pub const COUNT_LIMIT: usize = 24;
pub const BYTE_LIMIT: usize = 48_000;
pub const METADATA_BYTES: usize = 16_000;
pub const NEXT: usize = 2;
pub const RETRY_DELAYS: [u64; 3] = [0, 1, 3];

#[cfg(test)]
#[path = "../../tests/core/tests.rs"]
mod tests;
pub const BATCH: usize = 12;
// Four bisections isolate a single bad cue in a 12-line window. Limit the
// whole run too, so a broken translator cannot multiply every batch.
pub const WINDOW_SPLITS: usize = 4;
pub const JOB_SPLITS: usize = 8;

pub struct Decision<'a> {
    pub stage: &'static str,
    pub message: &'static str,
    pub code: &'a str,
    pub retryable: bool,
    pub split_batch: bool,
    pub index: Option<u64>,
}
pub fn classify<'a>(
    status: u16,
    code: &'a str,
    stage: &str,
    index: Option<u64>,
    retryable: bool,
    bare: bool,
) -> Decision<'a> {
    let stage = match stage {
        "request" => "request",
        "translation" => "translation",
        "proofread" => "proofread",
        _ => "service",
    };
    let (code, message, transient) = match service_message(code) {
        Some((message, transient)) => (code, message, transient),
        None => ("http", status_message(status), true),
    };
    // An explicit refusal can veto a retry. Untrusted hints cannot force
    // resubmission after authentication, quota or other permanent failures.
    let retryable = transient && retryable && matches!(status, 429 | 502 | 503);
    // A legacy gateway may return a bare 502. Structured errors must
    // explicitly describe an output defect, never quota or moderation.
    let split_batch = status == 502
        && (bare
            || matches!(
                code,
                "output_count" | "output_invalid_json" | "output_invalid_text" | "output_markup"
            ));

    Decision {
        stage,
        message,
        code,
        retryable,
        split_batch,
        index: index.filter(|i| *i < COUNT_LIMIT as u64),
    }
}
pub fn service_message(code: &str) -> Option<(&'static str, bool)> {
    let hint = match code {
        "unauthorized" => (status_message(401), false),
        "not_found" => (status_message(404), false),
        "method_not_allowed" => (status_message(405), false),
        "body_too_large" => (
            "翻译请求体超过 100,000 字节。请缩短上下文或减少每批文本量",
            false,
        ),
        "batch_too_large" => (
            "翻译批次过大。请按 UTF-8 拆分原文，每批不超过 48,000 字节",
            false,
        ),
        "unsupported_media_type" => (status_message(415), false),
        "invalid_json" => (
            "翻译服务未收到完整 JSON。请检查接口编码和代理是否截断了请求体",
            false,
        ),
        "invalid_request" => (status_message(400), false),
        "invalid_language" => (
            "翻译目标语言无效。请检查媒体库的语言代码，例如 zh-CN 或 en-US",
            false,
        ),
        "invalid_count" => ("翻译批次条数无效。请按每批 1 至 24 条拆分原文", false),
        "invalid_text" => (
            "翻译原文为空或含空字符。请检查源字幕或元数据并清理无效内容",
            false,
        ),
        "text_too_long" => (
            "翻译原文过长。请将单条字幕或元数据精简到 4000 字以内",
            false,
        ),
        "invalid_fields" => (
            "翻译字段无效。请让字段名逐一对应原文，每个名称不超过 64 字节",
            false,
        ),
        "invalid_context" => (
            "翻译上下文无效。请限制为三对前文和两条后文，每段须非空且不超过 4000 字",
            false,
        ),
        "busy" => (
            "翻译服务正在处理其他批次。请稍后重试，频繁出现时请减少并发任务",
            true,
        ),
        "provider_auth" => (
            "模型服务鉴权失败。请在翻译服务中检查密钥及访问权限并重启",
            false,
        ),
        "provider_quota" => (
            "模型服务额度不足。请检查翻译服务所用账号的余额和配额，恢复后重试",
            false,
        ),
        "provider_model" => (
            "翻译模型不可用。请在翻译服务中核对模型名称和模型访问权限并重启",
            false,
        ),
        "provider_timeout" => (
            "翻译服务等待模型响应超时。请检查模型服务状态和用量，确认原请求是否完成后再重试",
            false,
        ),
        "provider_unavailable" => (
            "模型服务暂不可用。请检查翻译服务到模型提供方的网络和服务状态后重试",
            true,
        ),
        "provider_rate_limit" => ("模型服务已限流。请降低并发或等待限流解除后重试", true),
        "provider_rejected" => (
            "模型服务拒绝请求。请核对模型参数、输入长度和账号权限后再试",
            false,
        ),
        "provider_content_filtered" => (
            "模型服务拒绝处理这批内容。请检查来源文字或手动提供译文",
            false,
        ),
        "provider_too_large" => ("模型响应过大。请缩短原文或减少每批条数后重试", false),
        "provider_read" => (
            "模型响应读取中断。请检查网络和代理超时设置，核实模型用量后再决定是否重试",
            false,
        ),
        "provider_invalid_json" => (
            "模型服务返回的数据格式无效。请核对模型接口及代理返回值后再试",
            false,
        ),
        "provider_truncated" => ("模型输出被截断。请缩短原文或减少每批条数后重试", false),
        "provider_empty" => ("模型没有返回译文。请核对模型配置与输入内容后重试", false),
        "output_invalid_json" => (
            "模型未按 JSON 格式返回译文。请重试，仍失败时请检查模型的 JSON 输出支持",
            true,
        ),
        "output_count" => (
            "模型返回的译文条目缺失或错位。请重试，仍失败时请减少每批条数",
            true,
        ),
        "output_invalid_text" => (
            "模型译文为空、过长或含非法格式。请检查源文本和字幕分行后重试",
            true,
        ),
        "output_markup" => (
            "模型改动了字幕或原文的格式标签。请核对 HTML 和 ASS 标记后重试",
            true,
        ),
        _ => return None,
    };
    Some(hint)
}

fn status_message(status: u16) -> &'static str {
    match status {
        300..=399 => "翻译服务返回重定向。请配置最终服务地址，避免令牌被转发",
        400 | 422 => "翻译请求格式无效。请核对翻译接口的字段及类型",
        401 | 403 => "翻译服务鉴权失败。请核对片屿与翻译服务的访问令牌及代理授权设置，修改后重启",
        404 => "找不到翻译接口。请核对服务根地址和路径前缀，共用地址无需附加 Translate 方法路径",
        405 => "翻译接口不接受 POST。请检查接口地址和反向代理允许的请求方法",
        413 => "翻译请求过大。请减少每批文本量，并检查代理和翻译服务的请求体上限",
        415 => "翻译服务不接受当前请求格式。请检查接口和代理的 Content-Type 配置",
        429 => "翻译服务已限流。请减少并发任务，稍后重试",
        502 => "翻译网关请求失败。请检查翻译服务、模型连接和校对日志后重试",
        503 => "翻译服务请求失败（503）。请检查 /health 和服务负载，恢复后重试",
        408 | 504 => "翻译网关超时。请检查代理和模型服务状态，确认原请求是否完成后再重试",
        _ => "翻译服务请求失败。请根据日志中的 HTTP 状态码核对服务地址和代理配置",
    }
}

/// Resume at the first unaccepted cue, preserving the original window boundaries.
pub struct Batches {
    total: usize,
    start: usize,
    ends: Vec<usize>,
    splits: usize,
    budget: usize,
}

#[derive(Clone, Copy)]
pub struct Batch {
    pub start: usize,
    pub end: usize,
    splittable: bool,
    reduced: bool,
}

impl Batches {
    pub fn new(total: usize, start: usize, adaptive: bool) -> Self {
        Self {
            total,
            start,
            ends: Vec::with_capacity(WINDOW_SPLITS + 1),
            splits: 0,
            budget: if adaptive { JOB_SPLITS } else { 0 },
        }
    }

    pub fn current(&mut self) -> Option<Batch> {
        let start = self.start;
        if start >= self.total {
            return None;
        }
        if self.ends.is_empty() {
            self.splits = 0;
            self.ends
                .push(start.saturating_add(BATCH - start % BATCH).min(self.total));
        }
        let end = *self.ends.last()?;
        Some(Batch {
            start,
            end,
            reduced: self.splits > 0,
            splittable: end - start > 1 && self.splits < WINDOW_SPLITS && self.budget > 0,
        })
    }

    pub fn accept(&mut self) {
        if let Some(end) = self.ends.pop() {
            self.start = end;
        }
    }

    pub fn split(&mut self) {
        if let Some(batch) = self.current().filter(|batch| batch.splittable) {
            self.budget -= 1;
            self.splits += 1;
            self.ends.push(batch.start + (batch.end - batch.start) / 2);
        }
    }
}

/// The transport classifies a failed submission without giving the retry
/// loop access to files, user settings, leases or the text of the request.
pub struct Rejection<E> {
    pub error: E,
    pub split: bool,
    pub retry: bool,
}

pub trait Transport: Send {
    type Value: Send;
    type Error: Send;
    fn attempt(
        &mut self,
        delay: Duration,
    ) -> impl Future<Output = Result<Self::Value, Rejection<Self::Error>>> + Send;
}

impl Batch {
    /// None requests a smaller batch. A child never starts a new retry loop.
    pub async fn submit<T: Transport>(
        self,
        transport: &mut T,
    ) -> Result<Option<T::Value>, T::Error> {
        let mut waits = RETRY_DELAYS.into_iter();
        let mut wait = waits.next().expect("initial attempt");
        loop {
            match transport.attempt(Duration::from_secs(wait)).await {
                Ok(value) => return Ok(Some(value)),
                Err(failure) if self.can_split(wait, failure.split) => return Ok(None),
                Err(failure) => {
                    if !self.retry(wait, failure.retry) {
                        return Err(failure.error);
                    }
                    wait = waits.next().expect("retry budget");
                }
            }
        }
    }

    pub fn can_split(self, wait: u64, allowed: bool) -> bool {
        self.splittable && wait == 0 && allowed
    }

    pub fn retry(self, wait: u64, retryable: bool) -> bool {
        retryable && !self.reduced && Some(&wait) != RETRY_DELAYS.last()
    }
}

/// Keep each metadata request within both the field count and UTF-8 byte limits.
pub fn metadata_batches<'a, 'b>(
    mut fields: &'a [(&'b String, &'b String)],
) -> impl Iterator<Item = &'a [(&'b String, &'b String)]> {
    std::iter::from_fn(move || {
        while !fields.is_empty() {
            let mut bytes = 0;
            let count = fields
                .iter()
                .take(COUNT_LIMIT)
                .take_while(|(_, text)| {
                    bytes += text.len();
                    bytes <= METADATA_BYTES && text.chars().count() <= TEXT_LIMIT
                })
                .count();
            if count == 0 {
                fields = &fields[1..];
                continue;
            }
            let (batch, rest) = fields.split_at(count);
            fields = rest;
            return Some(batch);
        }
        None
    })
}

pub const METADATA_DEADLINE: Duration = Duration::from_secs(40);
pub const METADATA_COOLDOWN: Duration = Duration::from_secs(30);
pub const METADATA_RESERVE: Duration = Duration::from_millis(100);
pub fn valid_metadata_text(value: &str) -> bool {
    !value.trim().is_empty() && !value.contains('\0') && value.chars().count() <= 8000
}
/// A gateway may explicitly allow a second attempt. The caller supplies
/// the batches and assembles the answers. Never repeat an ambiguous timeout.
pub async fn retry_gateway<T>(
    result: Result<T, (Option<u16>, bool)>,
    retry: impl AsyncFnOnce() -> Option<T>,
) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err((Some(502), true)) => retry().await,
        Err(_) => None,
    }
}

pub const PRIMARY_COOLDOWN: Duration = Duration::from_secs(60);
pub fn switch(retryable: bool, code: &str) -> bool {
    retryable || code == "connect"
}

/// Allow an explicitly safe standby switch without replaying a failed
/// provider stage on the same endpoint.
pub fn repeat(retryable: bool, code: &str) -> bool {
    retryable && !matches!(code, "provider_unavailable" | "provider_rate_limit")
}
pub fn split(suggested: bool, remote: bool, retryable: bool) -> bool {
    suggested && (!remote || retryable)
}
pub fn local_split(code: &str) -> bool {
    code == "unexpected_translation_count"
}
pub fn combined_split(first: bool, second: Option<bool>) -> Option<bool> {
    if first { second } else { Some(false) }
}
pub fn rpc_retry(
    error: bool,
    retryable: Option<bool>,
    details: bool,
    typed: Option<(&str, bool)>,
) -> bool {
    !error
        && retryable.unwrap_or(true)
        && match typed {
            Some((code, retry)) => retry && service_message(code).is_some(),
            None => !details,
        }
}
pub fn rejected(
    status: u16,
    code: Option<&str>,
    typed: bool,
) -> Option<(&'static str, &'static str)> {
    (status == 429 && code == Some("resource_exhausted") && !typed).then_some((
        "resource_exhausted",
        "翻译服务拒绝了请求。请检查请求体是否超过 100,000 字节及服务的资源限制",
    ))
}
