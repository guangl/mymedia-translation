use super::{Code, Failure};
use crate::mymedia::translation::v1::TranslationFailure;
use axum::http::header::RETRY_AFTER;
use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};
use buffa::Message;
use serde_json::{Value, json};

#[test]
fn every_error_has_documented_status_and_recovery_instructions() {
    let api: Value = serde_json::from_str(include_str!("../../../docs/openapi.json")).unwrap();
    let codes = api["components"]["schemas"]["Error"]["properties"]["code"]["enum"]
        .as_array()
        .unwrap();
    assert_eq!(codes.len(), Code::ALL.len(), "请核对 OpenAPI 的错误码清单");

    for &code in Code::ALL {
        let details = code.details();
        let name = json!(code);
        let name = name.as_str().unwrap();
        assert!(!details.message.trim().is_empty(), "{name}");
        assert!(!details.action.trim().is_empty(), "{name}");
        assert!(codes.iter().any(|entry| entry == name), "{name}");
        let response = &api["paths"]["/mymedia.translation.v1.TranslationService/Translate"]["post"]
            ["responses"][details.status.as_str()];
        assert!(
            response["x-error-codes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry == name),
            "请同步更新 OpenAPI 中的 {name} 和 HTTP 状态"
        );
        let sample = &response["content"]["application/json"]["examples"][name]["value"];
        if !sample.is_null() {
            assert_eq!(
                sample["message"],
                format!("{}{}", details.message, details.action)
            );
            let error = decode(sample["details"][0]["value"].as_str().unwrap());
            assert_eq!(error.retryable, details.retryable);
            assert_eq!(error.code, name);
        }

        if details.status.is_server_error() {
            for stage in ["translation", "proofread"] {
                check_response(code, name, stage, None);
                if matches!(
                    code,
                    Code::OutputCount | Code::OutputInvalidText | Code::OutputMarkup
                ) {
                    check_response(code, name, stage, Some(2));
                }
            }
        } else {
            let index = matches!(code, Code::InvalidText | Code::TextTooLong).then_some(0);
            check_response(code, name, "request", index);
        }
        println!("SCENARIO error.{name}");
    }
}

fn check_response(code: Code, name: &str, stage: &'static str, index: Option<usize>) {
    let details = code.details();
    let mut failure = if stage == "request" {
        Failure::from(code)
    } else {
        code.at(stage)
    };
    if let Some(i) = index {
        failure = failure.item(i);
    }
    let response = failure.rpc();
    assert_eq!(response.http_status(), details.status, "{name}");
    assert_eq!(
        response.message.as_ref().unwrap().as_str(),
        format!("{}{}", details.message, details.action)
    );
    assert_eq!(
        response
            .response_headers()
            .get(RETRY_AFTER)
            .map(|v| v.as_bytes()),
        (code == Code::Busy).then_some(b"1".as_slice()),
        "{name}"
    );
    let [detail] = response.details.as_slice() else {
        panic!("missing {name}")
    };
    assert_eq!(detail.type_url, "mymedia.translation.v1.TranslationFailure");
    let error = decode(detail.value.as_deref().unwrap());
    assert_eq!(error.code, name);
    assert_eq!(error.stage, stage);
    assert_eq!(error.retryable, details.retryable);
    assert_eq!(error.index, index.map(|i| i as u32));
}

fn decode(value: &str) -> TranslationFailure {
    TranslationFailure::decode_from_slice(&STANDARD_NO_PAD.decode(value).unwrap()).unwrap()
}
