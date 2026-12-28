//! Release binaries ignore the loopback provider override. Never test translations against them.
#![cfg(debug_assertions)]

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};
use buffa::Message;
use mymedia::translation::v1::{TranslateRequest, TranslateResponse, TranslationFailure};
use reqwest::{Client, RequestBuilder, redirect::Policy};
use serde_json::{Value, json};
use std::{
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    net::TcpListener,
    time::{sleep, timeout},
};

connectrpc::include_generated!();

const KEY: &str = "MYMEDIA_DEEPSEEK_API_KEY";
const TOKEN: &str = "MYMEDIA_TRANSLATION_TOKEN";

fn command() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mymedia-translation"));
    cmd.env_clear()
        .envs(std::env::var_os("LLVM_PROFILE_FILE").map(|path| ("LLVM_PROFILE_FILE", path)));
    cmd
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn reports_version_and_rejects_unsupported_options_before_startup() {
    let version = command().arg("--version").output().unwrap();
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        concat!("mymedia-translation ", env!("CARGO_PKG_VERSION"))
    );
    let invalid = command().arg("--unsupported").output().unwrap();
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("--version"));
}

#[test]
fn startup_identifies_the_missing_setting_without_printing_credentials() {
    // Keep the address occupied so even a regression cannot block this test on serve().
    let occupied = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    for (missing, supplied) in [(TOKEN, KEY), (KEY, TOKEN)] {
        let output = command()
            .env("MYMEDIA_BIND", occupied.local_addr().unwrap().to_string())
            .env(supplied, "startup-secret")
            .output()
            .unwrap();
        let message = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && message.contains(missing),
            "{message}"
        );
        assert!(!message.contains("startup-secret"));
    }
}

async fn model(
    State(calls): State<Arc<AtomicUsize>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, &'static str)> {
    let attempt = calls.fetch_add(1, Ordering::Relaxed);
    assert_eq!(headers["authorization"], "Bearer fixture");
    let input: Value =
        serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
    let reply = match input["texts"]["0"].as_str().unwrap() {
        "temporary" => match attempt {
            5 | 7 => return Err((StatusCode::SERVICE_UNAVAILABLE, "retry")),
            6 if input.get("drafts").is_none() => json!({"0":"初译"}),
            8 if input["drafts"]["0"] == "初译" => json!({"0":"译文"}),
            _ => panic!("a completed phase was repeated"),
        },
        "unavailable" => return Err((StatusCode::SERVICE_UNAVAILABLE, "retry")),
        "uncertain" => return Err((StatusCode::GATEWAY_TIMEOUT, "unknown")),
        "auth-secret" => return Err((StatusCode::UNAUTHORIZED, "upstream-secret")),
        "review-secret" if input.get("drafts").is_some() => json!({}),
        "review-secret" => json!({"0":"draft-secret"}),
        "Hello" if input.get("drafts").is_some() => {
            assert_eq!(input["drafts"], json!({"0":"您好","1":"再见"}));
            json!({"1":null,"0":"你好"})
        }
        "Hello" => {
            assert_eq!(input["subtitle"], true);
            assert_eq!(input["context"]["previous"], json!([["Earlier", "之前"]]));
            assert_eq!(input["context"]["next"], json!(["Later"]));
            json!({"1":"再见","0":"您好"})
        }
        _ => panic!("unexpected provider request"),
    };
    Ok(Json(
        json!({"choices":[{"message":{"content":reply.to_string()}}]}),
    ))
}

async fn error(req: RequestBuilder, status: u16, code: &str, stage: &str, retryable: bool) {
    let response = req.send().await.unwrap();
    assert_eq!(response.status(), status, "{code}");
    assert!(
        response.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("application/json")
    );
    let body: Value = response.json().await.unwrap();
    assert!(!body.to_string().contains("-secret"));
    let rpc_code = match status {
        401 => "unauthenticated",
        400 => "invalid_argument",
        502 | 504 => "unavailable",
        _ => panic!("unexpected status"),
    };
    assert_eq!(body["code"], rpc_code);
    let detail = &body["details"][0];
    assert_eq!(detail["type"], "mymedia.translation.v1.TranslationFailure");
    let wire = STANDARD_NO_PAD
        .decode(detail["value"].as_str().unwrap())
        .unwrap();
    let error = TranslationFailure::decode_from_slice(&wire).unwrap();
    assert_eq!(error.code, code);
    assert_eq!(error.stage, stage);
    assert_eq!(error.retryable, retryable);
    assert!(
        body["message"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty())
    );
}

#[tokio::test]
async fn connect_contract_and_provider_isolation() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let calls = Arc::new(AtomicUsize::new(0));
    let api = Router::new()
        .route("/chat/completions", post(model))
        .with_state(calls.clone());
    let fixture = tokio::spawn(async move { axum::serve(listener, api).await.unwrap() });
    let bind = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let mut server = Server(
        command()
            .env("MYMEDIA_BIND", bind.to_string())
            .env("MYMEDIA_DEEPSEEK_TEST_PORT", port.to_string())
            .env(KEY, "model-secret")
            .env(TOKEN, "client-secret")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let client = Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let base = format!("http://{bind}");
    timeout(Duration::from_secs(8), async {
        loop {
            assert!(
                server.0.try_wait().unwrap().is_none(),
                "translator exited at startup"
            );
            if let Ok(health) = client.get(format!("{base}/health")).send().await {
                assert_eq!(health.status(), 204);
                break;
            }
            sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .expect("translator did not become ready");
    let head = client.head(format!("{base}/health")).send().await.unwrap();
    assert_eq!(head.status(), 204);
    assert!(head.bytes().await.unwrap().is_empty());
    println!("SCENARIO http.health");
    let url = format!("{base}/mymedia.translation.v1.TranslationService/Translate");
    let rpc = || client.post(&url).header("connect-protocol-version", "1");
    let submit = || rpc().bearer_auth("client-secret");
    let batch = |text: &str| submit().json(&json!({"targetLanguage":"zh","texts":[text]}));
    let malformed = submit()
        .header("content-type", "application/json")
        .body("{");
    let missing = submit().json(&json!({"texts":["input-secret"]}));
    let invalid = submit().json(&json!({"targetLanguage":"zh_CN","texts":["input-secret"]}));
    for (request, status) in [
        (client.get(format!("{base}/healthz")), 404),
        (client.post(format!("{base}/translate")), 404),
        (client.get(&url), 405),
        (submit().body("{}"), 415),
        (malformed, 400),
        (batch(&"x".repeat(100_001)), 429),
    ] {
        assert_eq!(request.send().await.unwrap().status(), status, "{status}");
    }
    for (request, status, code) in [
        (rpc().json(&json!({})), 401, "unauthorized"),
        (missing, 400, "invalid_language"),
        (invalid, 400, "invalid_language"),
    ] {
        error(request, status, code, "request", false).await;
    }
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    println!("SCENARIO http.reject_before_model");
    let subtitles = json!({
        "targetLanguage": "zh",
        "texts": ["Hello", "Bye"],
        "subtitle": true,
        "context": {"previous":[{"original":"Earlier","translation":"之前"}],"next":["Later"]}
    });
    let request: TranslateRequest = serde_json::from_value(subtitles).unwrap();
    let response = submit()
        .header("content-type", "application/proto")
        .body(request.encode_to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(
        json!(TranslateResponse::decode_from_slice(&response.bytes().await.unwrap()).unwrap()),
        json!({"translations":["你好","再见"],"proofread":true})
    );
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    println!("SCENARIO http.two_pass_subtitles");
    for (input, code, stage, retryable) in [
        ("auth-secret", "provider_auth", "translation", false),
        ("review-secret", "output_count", "proofread", true),
    ] {
        error(batch(input), 502, code, stage, retryable).await;
    }
    assert_eq!(calls.load(Ordering::Relaxed), 5);
    println!("SCENARIO http.fail_closed");
    // The consumer sends just one text. Both stages recover independently.
    let response = submit()
        .json(&json!({"targetLanguage":"zh","texts":["temporary"],"retries":2}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(
        response.json::<Value>().await.unwrap()["translations"],
        json!(["译文"])
    );
    assert_eq!(calls.load(Ordering::Relaxed), 9);
    error(
        batch("unavailable"),
        502,
        "provider_unavailable",
        "translation",
        true,
    )
    .await;
    assert_eq!(calls.load(Ordering::Relaxed), 11);
    error(
        batch("uncertain"),
        504,
        "provider_timeout",
        "translation",
        false,
    )
    .await;
    assert_eq!(calls.load(Ordering::Relaxed), 12);
    for (retries, expected) in [(0, 13), (2, 16)] {
        let request = TranslateRequest {
            target_language: "zh".into(),
            texts: vec!["unavailable".into()],
            retries: Some(retries),
            ..Default::default()
        };
        error(
            submit()
                .header("content-type", "application/proto")
                .body(request.encode_to_vec()),
            502,
            "provider_unavailable",
            "translation",
            true,
        )
        .await;
        assert_eq!(calls.load(Ordering::Relaxed), expected);
    }
    #[cfg(unix)]
    {
        assert!(
            Command::new("kill")
                .args(["-TERM", &server.0.id().to_string()])
                .status()
                .unwrap()
                .success()
        );
        timeout(Duration::from_secs(5), async {
            loop {
                if let Some(status) = server.0.try_wait().unwrap() {
                    assert!(status.success(), "{status}");
                    break;
                }
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("SIGTERM did not stop the service");
        println!("SCENARIO shutdown.sigterm");
    }
    #[cfg(not(unix))]
    {
        server.0.kill().unwrap();
        server.0.wait().unwrap();
    }
    let stdout = server.0.stdout.take().unwrap();
    let stderr = server.0.stderr.take().unwrap();
    for log in [
        std::io::read_to_string(stdout),
        std::io::read_to_string(stderr),
    ] {
        assert!(!log.unwrap().contains("-secret"));
    }
    println!("SCENARIO http.private_logs");
    fixture.abort();
}
