use super::{Input, Service, translate, translations};
use crate::{error::Code, provider::Model};
use axum::{Json, Router, http::StatusCode, routing::post};
use reqwest::Client;
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::Semaphore};

#[test]
fn preserves_cue_order_and_rejects_missing_or_unsafe_lines() {
    let source = ["Hello".into(), "Bye".into()];
    assert_eq!(
        translations(r#"{"1":" 再见 ","0":"你好"}"#, &source, true, None).unwrap(),
        ["你好", "再见"]
    );
    let one = &source[..1];
    for (bad, expected) in [
        ("{", Code::OutputInvalidJson),
        (r#"{"1":"错位"}"#, Code::OutputCount),
        (r#"{"0":""}"#, Code::OutputInvalidText),
        (r#"{"0":"A\nB"}"#, Code::OutputInvalidText),
        (r#"{"0":"-->"}"#, Code::OutputInvalidText),
        (r#"{"0":"a","1":"b"}"#, Code::OutputCount),
        (r#"{"0":null}"#, Code::OutputInvalidText),
        (r#"{"0":"<i>你好</i>"}"#, Code::OutputMarkup),
    ] {
        assert_eq!(
            translations(bad, one, true, None).unwrap_err().code,
            expected,
            "{bad}"
        );
    }
    assert_eq!(
        translations(r#"{"0":"A\nB"}"#, one, false, None).unwrap(),
        ["A\nB"]
    );
}

#[tokio::test]
async fn validates_batches_before_reserving_translation_capacity() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let service = Service {
        authorization: "Bearer test".into(),
        slots: Semaphore::new(1),
        client: Client::builder().no_proxy().build().unwrap(),
        model: Model {
            endpoint: format!("http://{}/", listener.local_addr().unwrap())
                .parse()
                .unwrap(),
            model: "fixture".into(),
            api_key: "fixture".into(),
        },
    };
    let app = Router::new().route(
        "/",
        post(|Json(body): Json<Value>| async move {
            let payload: Value =
                serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
            let reply = match payload["texts"]["0"].as_str().unwrap() {
                "Hello" if payload["context"]["next"][0] == "Bye" => json!({"0":"你好"}),
                "Home" if payload["fields"][0] == "title" => json!({"0":"家"}),
                // A valid draft must never be returned when the second pass fails.
                "Review failed" if payload.get("drafts").is_none() => json!({"0":"初译"}),
                "Truncated" => {
                    return Ok(Json(json!({"choices":[{
                        "finish_reason":"length", "message":{"content":"{\"0\":\"初译\"}"}
                    }]})));
                }
                "Oversized" => {
                    return Ok(Json(json!({
                        "padding":"x".repeat(256 * 1024),
                        "choices":[{"message":{"content":"{\"0\":\"初译\"}"}}]
                    })));
                }
                "<i>Hello</i>" => json!({"0":"你好"}),
                _ => return Err(StatusCode::SERVICE_UNAVAILABLE),
            };
            Ok(Json(
                json!({"choices":[{"message":{"content":reply.to_string()}}]}),
            ))
        }),
    );
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let send = |value| translate(&service, serde_json::from_value::<Input>(value).unwrap());
    let valid = json!({"target_language":"zh-CN","texts":["Home"],"fields":["title"]});
    let slot = service.slots.acquire().await.unwrap();
    for (key, value, code) in [
        ("target_language", json!("zh_CN"), Code::InvalidLanguage),
        ("fields", json!(["a", "b"]), Code::InvalidFields),
        ("fields", json!(["x".repeat(65)]), Code::InvalidFields),
        ("texts", json!([" "]), Code::InvalidText),
        ("texts", json!(["a\0b"]), Code::InvalidText),
        ("texts", json!(["字".repeat(4001)]), Code::TextTooLong),
        (
            "context",
            json!({"next":["a","b","c"]}),
            Code::InvalidContext,
        ),
        (
            "context",
            json!({"previous":[["a"," "]]}),
            Code::InvalidContext,
        ),
    ] {
        let mut bad = valid.clone();
        bad[key] = value;
        assert_eq!(send(bad).await.unwrap_err().code, code);
    }
    for (texts, code) in [
        (Vec::new(), Code::InvalidCount),
        (vec!["x".to_owned(); 25], Code::InvalidCount),
        (vec!["字".repeat(4000); 5], Code::BatchTooLarge),
    ] {
        let bad = json!({"target_language":"zh", "texts":texts});
        assert_eq!(send(bad).await.unwrap_err().code, code);
    }
    assert_eq!(send(valid.clone()).await.unwrap_err().code, Code::Busy);
    drop(slot);
    assert_eq!(send(valid).await.unwrap().0.translations, ["家"]);
    let subtitle = |text| json!({"target_language":"zh","texts":[text],"subtitle":true,"context":{"next":["Bye"]}});
    assert_eq!(
        send(subtitle("Hello")).await.unwrap().0.translations,
        ["你好"]
    );
    for (text, code) in [
        ("<i>Hello</i>", Code::OutputMarkup),
        ("unavailable", Code::ProviderUnavailable),
        ("Review failed", Code::ProviderUnavailable),
        ("Truncated", Code::ProviderTruncated),
        ("Oversized", Code::ProviderTooLarge),
    ] {
        assert_eq!(send(subtitle(text)).await.unwrap_err().code, code, "{text}");
    }
    task.abort();
}

#[test]
fn requires_one_safe_proofreading_decision_per_original() {
    let check = |reply: &str| {
        translations(
            reply,
            &["Hello".into(), "<i>See you tomorrow</i>".into()],
            true,
            Some(vec!["你好".into(), "<i>昨天见</i>".into()]),
        )
    };
    assert_eq!(
        check(r#"{"1":"<i>明天见</i>","0":null}"#).unwrap(),
        ["你好", "<i>明天见</i>"]
    );
    for (reply, code) in [
        (r#"{"1":null}"#, Code::OutputCount),
        (r#"{"0":null,"1":"明天见"}"#, Code::OutputMarkup),
        (r#"{"0":"bad\ncue","1":null}"#, Code::OutputInvalidText),
        (r#"{"0":false,"1":null}"#, Code::OutputInvalidText),
        (r#"{"0":null,"2":null}"#, Code::OutputCount),
        (r#"{"0":"-->","1":null}"#, Code::OutputInvalidText),
    ] {
        assert_eq!(check(reply).unwrap_err().code, code, "{reply}");
    }
}
