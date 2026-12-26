use super::{Model, completion, model_error, status_error};
use crate::error::Code;
use axum::{Json, Router, http::HeaderMap, routing::post};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::net::TcpListener;

#[test]
fn classifies_http_failures_without_forwarding_provider_messages() {
    for (status, expected) in [
        (302, Code::ProviderRejected),
        (400, Code::ProviderRejected),
        (401, Code::ProviderAuth),
        (402, Code::ProviderQuota),
        (403, Code::ProviderAuth),
        (404, Code::ProviderModel),
        (408, Code::ProviderTimeout),
        (422, Code::ProviderRejected),
        (429, Code::ProviderRateLimit),
        (500, Code::ProviderUnavailable),
        (502, Code::ProviderUnavailable),
        (503, Code::ProviderUnavailable),
        (504, Code::ProviderTimeout),
    ] {
        assert_eq!(
            status_error(StatusCode::from_u16(status).unwrap()),
            expected
        );
    }
    for body in [
        r#"{"error":{"param":"model"}}"#,
        r#"{"error":{"code":"model_not_found"}}"#,
        r#"{"error":{"message":"Model Not Exist"}}"#,
    ] {
        assert!(model_error(body.as_bytes()));
    }
    assert!(!model_error(b"gateway error"));
    assert!(!model_error(
        br#"{"error":{"message":"invalid model input"}}"#
    ));
}

#[test]
fn never_accepts_partial_or_filtered_text_as_a_completion() {
    for (reason, expected) in [
        ("length", Code::ProviderTruncated),
        ("content_filter", Code::ProviderContentFiltered),
        ("insufficient_system_resource", Code::ProviderUnavailable),
        ("aborted", Code::ProviderTruncated),
    ] {
        let body = json!({"choices":[{"finish_reason":reason, "message":{"content":"partial"}}]});
        assert_eq!(completion(body.to_string().as_bytes()), Err(expected));
    }
    assert_eq!(completion(b"{"), Err(Code::ProviderInvalidJson));
    assert_eq!(completion(br#"{"choices":[]}"#), Err(Code::ProviderEmpty));
    assert_eq!(
        completion(br#"{"choices":[{"message":{"content":" "}}]}"#),
        Err(Code::ProviderEmpty)
    );
    assert_eq!(
        completion(br#"{"choices":[{"finish_reason":"stop","message":{"content":"{}"}}]}"#)
            .unwrap(),
        "{}"
    );
}

#[tokio::test]
async fn isolates_invalid_model_and_request_timeout() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/chat/completions", listener.local_addr().unwrap());
    let model = Model {
        endpoint: endpoint.parse().unwrap(),
        model: "fixture-model".into(),
        api_key: "fixture-token".into(),
    };
    let client = Client::builder().no_proxy().build().unwrap();
    let send = |timeout| model.complete(&client, "instruction", json!({"id":1}), 42, timeout);
    // The socket is listening, but there is no application to issue a response.
    assert_eq!(
        send(Duration::from_millis(25)).await,
        Err(Code::ProviderTimeout)
    );
    let app = Router::new().route(
        "/chat/completions",
        post(|headers: HeaderMap, Json(body): Json<Value>| async move {
            assert_eq!(headers["authorization"], "Bearer fixture-token");
            assert_eq!(body["model"], "fixture-model");
            assert_eq!(body["messages"][0]["content"], "instruction");
            assert_eq!(body["messages"][1]["content"], r#"{"id":1}"#);
            assert_eq!(body["thinking"]["type"], "disabled");
            assert_eq!(body["response_format"]["type"], "json_object");
            assert_eq!(body["max_tokens"], 42);
            (
                StatusCode::BAD_REQUEST,
                Json(json!({"error":{"code":"invalid_model", "message":"sensitive"}})),
            )
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    assert_eq!(send(Duration::from_secs(3)).await, Err(Code::ProviderModel));
    server.abort();
}

#[test]
fn empty_selection_uses_the_default_model() {
    let model = Model::deepseek("fixture".into(), String::new());
    assert_eq!(model.model, "deepseek-flash");
}
