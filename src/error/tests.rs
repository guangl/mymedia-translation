use super::{Code, Failure};
use axum::{
    body::to_bytes,
    http::header::{CONTENT_TYPE, RETRY_AFTER},
    response::IntoResponse,
};
use serde_json::{Value, json};

#[tokio::test]
async fn every_error_has_documented_status_and_recovery_instructions() {
    let guide = include_str!("../../ERRORS.md");
    let rows: Vec<_> = guide
        .lines()
        .filter(|line| line.starts_with("| `"))
        .collect();
    assert_eq!(rows.len(), Code::ALL.len(), "请核对 ERRORS.md 的错误码清单");

    for &code in Code::ALL {
        let details = code.details();
        let name = json!(code);
        let name = name.as_str().unwrap();
        assert!(!details.message.trim().is_empty(), "{name}");
        assert!(!details.action.trim().is_empty(), "{name}");
        let action = details.action.replace('<', "&lt;").replace('>', "&gt;");
        let row = format!(
            "| `{name}` | {} | {} | {} | {} |",
            details.status.as_u16(),
            if details.retryable { "是" } else { "否" },
            details.message,
            action,
        );
        assert!(
            rows.contains(&row.as_str()),
            "请同步更新 ERRORS.md 中的 {name}"
        );

        if details.status.is_server_error() {
            for stage in ["translation", "proofread"] {
                check_response(code, name, stage, None).await;
                if matches!(
                    code,
                    Code::OutputCount | Code::OutputInvalidText | Code::OutputMarkup
                ) {
                    check_response(code, name, stage, Some(2)).await;
                }
            }
        } else {
            let index = matches!(code, Code::InvalidText | Code::TextTooLong).then_some(0);
            check_response(code, name, "request", index).await;
        }
        println!("SCENARIO error.{name}");
    }
}

async fn check_response(code: Code, name: &str, stage: &'static str, index: Option<usize>) {
    let details = code.details();
    let mut failure = if stage == "request" {
        Failure::from(code)
    } else {
        code.at(stage)
    };
    let mut expected = json!({
        "code": name,
        "stage": stage,
        "message": details.message,
        "action": details.action,
        "retryable": details.retryable,
    });
    if let Some(i) = index {
        failure = failure.item(i);
        expected["index"] = json!(i);
    }

    let response = failure.into_response();
    assert_eq!(response.status(), details.status, "{name}");
    assert_eq!(
        response.headers()[CONTENT_TYPE],
        "application/json",
        "{name}"
    );
    assert_eq!(
        response.headers().get(RETRY_AFTER).map(|v| v.as_bytes()),
        (code == Code::Busy).then_some(b"1".as_slice()),
        "{name}"
    );
    let bytes = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body, json!({"error": expected}), "{name}");
}
