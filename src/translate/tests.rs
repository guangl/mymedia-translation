use super::{Input, Service, translate, translations};
use crate::{error::Code, provider::Model};
use axum::{Json, Router, body::to_bytes, http::StatusCode, response::IntoResponse, routing::post};
use reqwest::Client;
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::Semaphore};

#[test]
fn accepts_input_limits_in_their_documented_units() {
    let mut batch = Input {
        target_language: "zh-Hans-419".into(),
        texts: vec!["字".repeat(4000); 4],
        subtitle: false,
        fields: vec!["片名".repeat(10) + "name"; 4],
        context: None,
    };
    batch.validate().unwrap();
    batch.fields[3].push('x');
    assert_eq!(batch.validate().unwrap_err().code, Code::InvalidFields);
    batch.fields.clear();
    batch.texts.push("x".into());
    assert_eq!(batch.validate().unwrap_err().code, Code::BatchTooLarge);
    batch.texts = vec!["x".into(); 24];
    batch.target_language = "a".repeat(32);
    batch.validate().unwrap();
    for target in ["a".into(), "a".repeat(33), "中文".into()] {
        batch.target_language = target;
        assert_eq!(batch.validate().unwrap_err().code, Code::InvalidLanguage);
    }
}

#[test]
fn checks_both_sides_of_subtitle_context() {
    let validate = |context: Value| {
        serde_json::from_value::<Input>(json!({
            "target_language":"zh", "texts":["Hi"], "subtitle":true, "context":context
        }))
        .unwrap()
        .validate()
    };
    let previous = vec![("Hello", "你好"); 3];
    validate(json!({"previous":previous,"next":["Bye","字".repeat(4000)]})).unwrap();
    for context in [
        json!({"previous":vec![("Hello", "你好"); 4]}),
        json!({"next":["a","b","c"]}),
        json!({"previous":[["a"," "]]}),
        json!({"previous":[["\0","a"]]}),
        json!({"next":["a","字".repeat(4001)]}),
    ] {
        assert_eq!(validate(context).unwrap_err().code, Code::InvalidContext);
    }
}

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
        (r#"{"0":"A\rB"}"#, Code::OutputInvalidText),
        (r#"{"0":"A\u0000B"}"#, Code::OutputInvalidText),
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

#[test]
fn limits_metadata_by_character_and_subtitles_by_utf8_byte_in_both_passes() {
    let source = ["Hello".into()];
    for (subtitle, at_limit) in [
        (false, "字".repeat(8000)),
        (true, format!("{}!", "字".repeat(1333))),
    ] {
        for drafts in [None, Some(vec!["初译".into()])] {
            let check = |text: &str| {
                translations(
                    &json!({"0":text}).to_string(),
                    &source,
                    subtitle,
                    drafts.clone(),
                )
            };
            assert_eq!(check(&at_limit).unwrap()[0], at_limit);
            assert_eq!(
                check(&format!("{at_limit}x")).unwrap_err().code,
                Code::OutputInvalidText
            );
        }
    }
}

#[test]
fn preserves_html_and_ass_markup_in_order() {
    let source = [r"{\an8}<i>Hello</i>".into()];
    let check = |text: &str| translations(&json!({"0":text}).to_string(), &source, true, None);
    check(r"{\an8}<i>你好</i>").unwrap();
    for bad in [
        r"{\an7}<i>你好</i>",
        r"<i>{\an8}你好</i>",
        r"{\an8}<b>你好</b>",
    ] {
        assert_eq!(check(bad).unwrap_err().code, Code::OutputMarkup);
    }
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
                "Hello" => {
                    assert_eq!(payload["context"]["next"][0], "Bye");
                    assert_eq!(payload["subtitle"], true);
                    assert!(payload.get("fields").is_none());
                    json!({"0":"你好"})
                }
                "Home" => {
                    assert_eq!(payload["fields"], json!(["title"]));
                    assert_eq!(payload["subtitle"], false);
                    assert!(payload.get("context").is_none());
                    if let Some(drafts) = payload.get("drafts") {
                        assert_eq!(drafts, &json!({"0":"家"}));
                        json!({"0":"归家"})
                    } else {
                        json!({"0":"家"})
                    }
                }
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
        ("context", json!({"next":[" "]}), Code::InvalidContext),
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
    let Json(reply) = send(valid).await.unwrap();
    assert!(reply.proofread);
    assert_eq!(reply.translations, ["归家"]);
    let subtitle = |text| json!({"target_language":"zh","texts":[text],"subtitle":true,"context":{"next":["Bye"]}});
    assert_eq!(
        send(subtitle("Hello")).await.unwrap().0.translations,
        ["你好"]
    );
    for (text, code, stage) in [
        ("<i>Hello</i>", Code::OutputMarkup, "translation"),
        ("unavailable", Code::ProviderUnavailable, "translation"),
        ("Review failed", Code::ProviderUnavailable, "proofread"),
        ("Truncated", Code::ProviderTruncated, "translation"),
        ("Oversized", Code::ProviderTooLarge, "translation"),
    ] {
        let err = send(subtitle(text)).await.unwrap_err();
        assert_eq!(err.code, code, "{text}");
        let body = to_bytes(err.into_response().into_body(), 8192)
            .await
            .unwrap();
        let response: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(response["error"]["stage"], stage, "{text}");
        assert_eq!(service.slots.available_permits(), 1);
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
