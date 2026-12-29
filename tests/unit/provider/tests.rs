use super::{MAX_RESPONSE, Model, completion, model_error, status_error};
use crate::error::Code;
use axum::{Json, Router, http::HeaderMap, routing::post};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{net::TcpListener, time::timeout};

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
    assert!(!model_error(br#"{"error":{}}"#));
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
    assert_eq!(
        completion(br#"{"choices":[{"message":{"content":"{}"}}]}"#).unwrap(),
        "{}"
    );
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
    let send = async |timeout| {
        model
            .complete(&client, "instruction", json!({"id":1}), 42, timeout, &mut 1)
            .await
    };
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
    let selected = Model::deepseek("fixture".into(), "custom-model".into());
    assert_eq!(selected.model, "custom-model");
}

#[tokio::test]
async fn distinguishes_invalid_headers_from_an_unreachable_provider() {
    // Resolve locally to no addresses, without relying on OS connection refusal.
    let client = Client::builder()
        .no_proxy()
        .resolve_to_addrs("provider.invalid", &[])
        .build()
        .unwrap();
    for (key, expected) in [
        ("invalid\nkey", Code::ProviderAuth),
        ("valid", Code::ProviderUnavailable),
    ] {
        let model = Model {
            endpoint: "http://provider.invalid/".parse().unwrap(),
            model: "test".into(),
            api_key: key.into(),
        };
        assert_eq!(
            model
                .complete(&client, "x", json!({}), 42, Duration::from_secs(3), &mut 1)
                .await,
            Err(expected)
        );
    }
}

// A socket fixture can disconnect before headers, send an incomplete body,
// or leave the body open until the request deadline.
async fn exchange(reply: &[u8], hold_open: bool) -> Result<String, Code> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let model = Model {
        endpoint: format!("http://{}/", listener.local_addr().unwrap())
            .parse()
            .unwrap(),
        model: "test".into(),
        api_key: "fixture".into(),
    };
    let client = Client::builder().no_proxy().build().unwrap();
    let server = async {
        let (socket, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut buf = [0; 1024];
        loop {
            socket.readable().await.unwrap();
            match socket.try_read(&mut buf) {
                Ok(0) => panic!("provider request incomplete"),
                Ok(n) => request.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                Err(e) => panic!("{e}"),
            }
            if let Some(end) = request.windows(4).position(|part| part == b"\r\n\r\n")
                && serde_json::from_slice::<Value>(&request[end + 4..]).is_ok()
            {
                break;
            }
        }
        let mut sent = 0;
        while sent < reply.len() {
            socket.writable().await.unwrap();
            match socket.try_write(&reply[sent..]) {
                Ok(0) => panic!("provider connection closed"),
                Ok(n) => sent += n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                Err(e) => panic!("{e}"),
            }
        }
        hold_open.then_some(socket)
    };
    let deadline = if hold_open {
        Duration::from_millis(750)
    } else {
        Duration::from_secs(3)
    };
    let mut retries = 1;
    let (result, connection) = tokio::join!(
        model.complete(&client, "x", json!({}), 42, deadline, &mut retries),
        timeout(Duration::from_secs(5), server)
    );
    let _socket = connection.expect("provider socket fixture timed out");
    result
}

#[tokio::test]
async fn rejects_broken_or_oversized_responses_and_stalled_bodies() {
    let short = b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n{";
    assert_eq!(exchange(b"", false).await, Err(Code::ProviderRead));
    assert_eq!(exchange(short, false).await, Err(Code::ProviderRead));
    assert_eq!(exchange(short, true).await, Err(Code::ProviderTimeout));
    let body = r#"{"choices":[{"message":{"content":"ok"}}]}"#;
    for (size, expected) in [
        (MAX_RESPONSE, Ok("ok".to_owned())),
        (MAX_RESPONSE + 1, Err(Code::ProviderTooLarge)),
    ] {
        let padding = " ".repeat(size - body.len());
        let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\n\r\n{body}{padding}");
        assert_eq!(exchange(reply.as_bytes(), false).await, expected);
    }
}

#[tokio::test]
async fn preserves_status_when_an_error_body_is_missing_or_invalid() {
    for response in [
        "HTTP/1.1 400 Bad Request\r\nContent-Length: 8\r\n\r\n{",
        "HTTP/1.1 422 Invalid\r\nContent-Length: 2\r\n\r\n{}",
    ] {
        assert_eq!(
            exchange(response.as_bytes(), false).await,
            Err(Code::ProviderRejected)
        );
    }
    let missing = r#"{"error":{"code":"model_not_found"}}"#;
    let response = format!(
        "HTTP/1.1 422 Invalid\r\nContent-Length: {}\r\n\r\n{missing}",
        missing.len()
    );
    assert_eq!(
        exchange(response.as_bytes(), false).await,
        Err(Code::ProviderModel)
    );
    assert_eq!(
        exchange(
            b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n",
            false
        )
        .await,
        Err(Code::ProviderUnavailable)
    );
}

#[tokio::test]
async fn honors_upstream_retry_after_without_replaying_a_post() {
    let result = exchange(
        b"HTTP/1.1 503 Service Unavailable\r\nRetry-After: 60\r\nContent-Length: 0\r\n\r\n",
        false,
    )
    .await;
    assert_eq!(result, Err(Code::ProviderUnavailable));
}

#[tokio::test]
async fn short_deadlines_do_not_spend_the_retry_budget() {
    assert_eq!(
        super::wait_for_retry(Duration::ZERO, tokio::time::Instant::now()).await,
        Err(Code::ProviderTimeout)
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let model = Model::deepseek("fixture".into(), String::new())
        .with_test_port(Some(listener.local_addr().unwrap().port().to_string()));
    let client = Client::builder().no_proxy().build().unwrap();
    let app = Router::new().route(
        "/chat/completions",
        post(|| async { StatusCode::SERVICE_UNAVAILABLE }),
    );
    let handle = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut retries = 1;
    assert_eq!(
        model
            .complete(
                &client,
                "test",
                json!({}),
                10,
                Duration::from_millis(200),
                &mut retries
            )
            .await,
        Err(Code::ProviderUnavailable)
    );
    assert_eq!(retries, 1);
    handle.abort();
}
