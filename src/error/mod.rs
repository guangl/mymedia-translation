//! Only static, operator-facing details are safe for HTTP responses and logs.
use axum::{
    Json,
    http::{HeaderValue, StatusCode, header::RETRY_AFTER},
    response::{IntoResponse, Response},
};
use serde::Serialize;
use serde_json::json;

#[cfg(test)]
mod tests;

struct Details {
    status: StatusCode,
    retryable: bool,
    message: &'static str,
    action: &'static str,
}

// Define identifiers and their public explanations together. A new variant
// must also have a matching entry in the troubleshooting guide.
macro_rules! catalog {
    ($($name:ident, $status:ident, $retry:literal, $message:literal, $action:literal;)*) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
        #[serde(rename_all = "snake_case")]
        pub(crate) enum Code { $($name,)* }

        impl Code {
            #[cfg(test)]
            const ALL: &'static [Self] = &[$(Self::$name,)*];

            fn details(self) -> Details {
                match self {
                    $(Self::$name => Details {
                        status: StatusCode::$status,
                        retryable: $retry,
                        message: $message,
                        action: $action,
                    },)*
                }
            }
        }
    };
}

catalog! {
    Unauthorized, UNAUTHORIZED, false,
        "翻译服务未收到有效的访问令牌。",
        "使用 Authorization: Bearer <令牌>，核对调用方和服务端的 MYMEDIA_TRANSLATION_TOKEN，修改后重启两端。";
    NotFound, NOT_FOUND, false,
        "请求路径不存在。",
        "检查反向代理路径前缀，使用 GET /health 或 POST /translate。";
    MethodNotAllowed, METHOD_NOT_ALLOWED, false,
        "该路径不支持当前 HTTP 方法。",
        "健康检查用 GET，翻译请求用 POST。";
    UnsupportedMediaType, UNSUPPORTED_MEDIA_TYPE, false,
        "请求未声明 JSON 格式。",
        "设置 Content-Type: application/json，并以 UTF-8 编码请求体。";
    BodyTooLarge, PAYLOAD_TOO_LARGE, false,
        "请求体超过 100,000 字节。",
        "缩短上下文或拆分批次，按序列化后的 JSON 字节数计算大小。";
    InvalidJson, BAD_REQUEST, false,
        "请求体不是完整的 JSON。",
        "检查 UTF-8 编码、引号、转义和末尾括号，确认传输未被截断。";
    InvalidRequest, UNPROCESSABLE_ENTITY, false,
        "请求缺少必填字段或字段类型错误。",
        "检查 target_language 字符串、texts 字符串数组、subtitle 布尔值、fields 数组和 context 对象。";
    InvalidLanguage, BAD_REQUEST, false,
        "目标语言代码无效。",
        "请使用 2 至 32 个英文字母、数字或连字符，例如 zh-CN 或 en-GB。";
    InvalidCount, BAD_REQUEST, false,
        "本批文本数量不在允许范围内。",
        "每批提交 1 至 24 条文本，按原顺序拆分过长的批次。";
    InvalidText, BAD_REQUEST, false,
        "待译文本为空白或含空字符。",
        "移除空白条目和 NUL 字符，同步调整对应的 fields。";
    TextTooLong, BAD_REQUEST, false,
        "单条待译文本超过 4,000 个字符。",
        "按语义分段，每条不超过 4,000 个字符，再按顺序合并译文。";
    BatchTooLarge, BAD_REQUEST, false,
        "本批待译文本合计超过 48,000 字节。",
        "按 UTF-8 字节数拆分 texts，并保留字段与文本的对应关系。";
    InvalidFields, BAD_REQUEST, false,
        "字段用途列表与文本不对应或字段名过长。",
        "省略 fields，或让字段名逐一对应 texts，每个名称最多 64 字节。";
    InvalidContext, BAD_REQUEST, false,
        "字幕上下文的数量或内容不符合要求。",
        "previous 最多三对原文和译文，next 最多两条后文，每段须非空、不含 NUL，且不超过 4,000 个字符。";
    Busy, TOO_MANY_REQUESTS, true,
        "三个并发翻译名额已占满。",
        "降低并发，等待至少一秒后逐步延长重试间隔。";
    ProviderTimeout, GATEWAY_TIMEOUT, false,
        "模型请求超时，处理结果未知。",
        "检查模型服务和网络延迟，核实用量后再决定是否缩小批次重试，避免重复计费。";
    ProviderUnavailable, BAD_GATEWAY, true,
        "无法连接 DeepSeek 或模型服务暂不可用。",
        "检查翻译容器的 DNS、网络和证书，确认模型服务恢复后再试。";
    ProviderAuth, BAD_GATEWAY, false,
        "DeepSeek 拒绝了模型密钥或访问权限。",
        "核对翻译进程的 MYMEDIA_DEEPSEEK_API_KEY 和模型权限，更正后重启翻译服务。";
    ProviderQuota, BAD_GATEWAY, false,
        "DeepSeek 账户可用额度不足。",
        "检查模型账户余额和用量限制，恢复额度后再提交。";
    ProviderRateLimit, BAD_GATEWAY, true,
        "DeepSeek 对请求限流。",
        "降低请求速率和并发，等待限流解除后再试。";
    ProviderRejected, BAD_GATEWAY, false,
        "DeepSeek 拒绝了当前请求。",
        "检查模型是否支持 JSON 输出和请求参数，减少文本或上下文后再提交。";
    ProviderTooLarge, BAD_GATEWAY, false,
        "模型响应超过 256 KiB。",
        "减少每批文本数量和长度，检查上游网关是否返回异常内容。";
    ProviderRead, BAD_GATEWAY, false,
        "模型响应在传输中断开，处理结果未知。",
        "检查网络和代理超时设置，核实模型用量后再决定是否重试。";
    ProviderInvalidJson, BAD_GATEWAY, false,
        "模型接口返回了无效的 JSON 响应。",
        "检查上游服务状态和网关响应格式，确认恢复正常后再试。";
    ProviderTruncated, BAD_GATEWAY, false,
        "模型未完整生成结果。",
        "减少单批文本和上下文长度，核对模型的输出限制后再提交。";
    ProviderEmpty, BAD_GATEWAY, false,
        "模型没有返回可用的消息内容。",
        "检查模型和 JSON 输出配置，缩小批次后再提交。";
    ProviderContentFiltered, BAD_GATEWAY, false,
        "模型因内容限制停止生成。",
        "人工核对该批文本，按模型服务的使用要求处理，或改用人工翻译。";
    ProviderModel, BAD_GATEWAY, false,
        "模型名称无效或当前账户无法使用该模型。",
        "核对翻译进程的 MYMEDIA_DEEPSEEK_MODEL 和模型权限，修改后重启翻译服务。";
    OutputInvalidJson, BAD_GATEWAY, true,
        "模型生成的译文或校对结果不是 JSON 对象。",
        "缩小批次后重试，若持续失败，检查模型的 JSON 输出能力。";
    OutputCount, BAD_GATEWAY, true,
        "模型返回的编号或条数与原文不一致。",
        "拆分批次后按原有顺序重试，反复失败时人工核对该批文本。";
    OutputInvalidText, BAD_GATEWAY, true,
        "模型返回空值、非法字符、过长文本或无效字幕行。",
        "单独处理问题条目，字幕需为单行且不含时间箭头，必要时手工修订。";
    OutputMarkup, BAD_GATEWAY, true,
        "模型改变了 HTML 标签或 ASS 控制码。",
        "检查原文标签是否完整，单条重试或手工保留原有格式。";
}

#[derive(Debug)]
pub(crate) struct Failure {
    pub(crate) code: Code,
    stage: &'static str,
    index: Option<usize>,
}

impl Code {
    pub(crate) fn at(self, stage: &'static str) -> Failure {
        Failure {
            code: self,
            stage,
            index: None,
        }
    }
}

impl From<Code> for Failure {
    fn from(code: Code) -> Self {
        code.at("request")
    }
}

impl Failure {
    pub(crate) fn item(mut self, index: usize) -> Self {
        self.index = Some(index);
        self
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let details = self.code.details();
        let mut error = json!({
            "code": self.code,
            "stage": self.stage,
            "message": details.message,
            "action": details.action,
            "retryable": details.retryable,
        });
        if let Some(index) = self.index {
            error["index"] = json!(index);
        }
        if details.status.is_server_error() {
            tracing::warn!(stage=self.stage, code=?self.code, "翻译未完成");
        }
        let mut response = (details.status, Json(json!({"error":error}))).into_response();
        if self.code == Code::Busy {
            response
                .headers_mut()
                .insert(RETRY_AFTER, HeaderValue::from_static("1"));
        }
        response
    }
}
