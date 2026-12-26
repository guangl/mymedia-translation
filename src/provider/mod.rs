//! The only upstream for this service is DeepSeek. Provider errors never carry
//! the response body, bearer token, prompt or user-supplied content.
use crate::error::Code;
use reqwest::{Client, Response, StatusCode, Url};
use serde_json::{Value, json};
#[cfg(debug_assertions)]
use std::env;
use std::time::Duration;

#[cfg(test)]
mod tests;

const MAX_RESPONSE: usize = 256 * 1024;

pub(crate) struct Model {
    pub(crate) endpoint: Url,
    pub(crate) model: String,
    pub(crate) api_key: String,
}

impl Model {
    pub(crate) fn deepseek(key: String, model: String) -> Self {
        let model = if model.trim().is_empty() {
            "deepseek-flash".into()
        } else {
            model
        };
        #[cfg(debug_assertions)]
        if let Some(port) = env::var("MYMEDIA_DEEPSEEK_TEST_PORT")
            .ok()
            .and_then(|value| value.trim().parse::<u16>().ok())
        {
            return Self {
                endpoint: Url::parse(&format!("http://127.0.0.1:{port}/chat/completions"))
                    .expect("valid loopback URL"),
                model,
                api_key: "fixture".into(),
            };
        }
        Self {
            endpoint: Url::parse("https://api.deepseek.com/chat/completions")
                .expect("valid DeepSeek URL"),
            model,
            api_key: key,
        }
    }

    pub(crate) async fn complete(
        &self,
        client: &Client,
        prompt: &str,
        input: Value,
        limit: usize,
        timeout: Duration,
    ) -> Result<String, Code> {
        let mut response = client
            .post(self.endpoint.clone())
            .timeout(timeout)
            .bearer_auth(&self.api_key)
            .json(&json!({
                "model": self.model,
                "messages": [
                    {"role": "system", "content": prompt},
                    {"role": "user", "content": input.to_string()}
                ],
                "response_format": {"type": "json_object"},
                "temperature": 0.1,
                "thinking": {"type": "disabled"},
                "max_tokens": limit
            }))
            .send()
            .await
            .map_err(|error| {
                if error.is_timeout() {
                    Code::ProviderTimeout
                } else if error.is_builder() {
                    Code::ProviderAuth
                } else if error.is_connect() {
                    Code::ProviderUnavailable
                } else {
                    // A connection lost after dispatch may already have been billed.
                    Code::ProviderRead
                }
            })?;
        let status = response.status();
        if !status.is_success() {
            if matches!(
                status,
                StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY
            ) && let Ok(bytes) = read_body(&mut response).await
                && model_error(&bytes)
            {
                return Err(Code::ProviderModel);
            }
            return Err(status_error(status));
        }
        completion(&read_body(&mut response).await?)
    }
}

fn status_error(status: StatusCode) -> Code {
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Code::ProviderAuth,
        StatusCode::PAYMENT_REQUIRED => Code::ProviderQuota,
        StatusCode::NOT_FOUND => Code::ProviderModel,
        StatusCode::TOO_MANY_REQUESTS => Code::ProviderRateLimit,
        StatusCode::REQUEST_TIMEOUT | StatusCode::GATEWAY_TIMEOUT => Code::ProviderTimeout,
        _ if status.is_server_error() => Code::ProviderUnavailable,
        _ => Code::ProviderRejected,
    }
}

fn model_error(body: &[u8]) -> bool {
    let Ok(data) = serde_json::from_slice::<Value>(body) else {
        return false;
    };
    let error = &data["error"];
    error["param"] == "model"
        || matches!(
            error["code"].as_str(),
            Some("model_not_found" | "invalid_model")
        )
        || error["message"]
            .as_str()
            .is_some_and(|text| text.eq_ignore_ascii_case("Model Not Exist"))
}

async fn read_body(response: &mut Response) -> Result<Vec<u8>, Code> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| {
        if error.is_timeout() {
            Code::ProviderTimeout
        } else {
            Code::ProviderRead
        }
    })? {
        if bytes.len() + chunk.len() > MAX_RESPONSE {
            return Err(Code::ProviderTooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn completion(body: &[u8]) -> Result<String, Code> {
    let data: Value = serde_json::from_slice(body).map_err(|_| Code::ProviderInvalidJson)?;
    let choice = &data["choices"][0];
    if let Some(reason) = choice.get("finish_reason") {
        match reason.as_str() {
            Some("stop") => {}
            Some("content_filter") => return Err(Code::ProviderContentFiltered),
            Some("insufficient_system_resource") => return Err(Code::ProviderUnavailable),
            _ => return Err(Code::ProviderTruncated),
        }
    }
    choice["message"]["content"]
        .as_str()
        .filter(|text| !text.trim().is_empty())
        .map(str::to_owned)
        .ok_or(Code::ProviderEmpty)
}
